//! End-to-end tests of the core session without a GUI.

use std::fs;
use std::ops::Range;
use std::path::PathBuf;
use std::process::Command;
use std::time::{Duration, Instant};

use ide_core::config::ConfigPaths;
use ide_core::documents::{DiskState, DocumentId, SaveError};
use ide_core::languages::lsp::{ServerConfig, ServiceState};
use ide_core::languages::{Capability, HighlightClass, LanguageId};
use ide_core::text::{EditCommand, Movement, Selection, TextPosition};
use ide_core::trust::{DecisionSource, Permission};
use ide_core::{CommandOutcome, Ide, IdeEvent, IdeOptions, OpenWorkspaceError, SemanticStatus};

/// Path of the fake language server, building it if this test run did not.
fn fake_server() -> PathBuf {
    let exe = std::env::current_exe().unwrap();
    let dir = exe.parent().unwrap().parent().unwrap();
    let path = dir.join(format!("ide-fake-lsp{}", std::env::consts::EXE_SUFFIX));
    if !path.exists() {
        let status = Command::new(env!("CARGO"))
            .args(["build", "-p", "ide-languages", "--bin", "ide-fake-lsp"])
            .status()
            .unwrap();
        assert!(status.success());
    }
    assert!(path.exists(), "{} missing", path.display());
    path
}

struct Fixture {
    _dir: tempfile::TempDir,
    root: PathBuf,
    config: PathBuf,
}

fn fixture() -> Fixture {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("project");
    fs::create_dir_all(root.join("src")).unwrap();
    fs::write(root.join("src/main.rs"), "fn main() {\n    helper();\n}\n").unwrap();
    fs::write(
        root.join("src/lib.rs"),
        "pub fn helper() {}\n// TODO: tidy\n",
    )
    .unwrap();
    fs::write(root.join("app.ts"), "const answer: number = 42;\n").unwrap();
    let config = dir.path().join("config");
    Fixture {
        root,
        config,
        _dir: dir,
    }
}

fn ide(fixture: &Fixture) -> Ide {
    ide_with_server(fixture, &[])
}

/// [`ide`], its Rust server started with `args`.
fn ide_with_server(fixture: &Fixture, args: &[&str]) -> Ide {
    let mut options = IdeOptions::new(ConfigPaths::at(&fixture.config));
    options.server_overrides = vec![(
        LanguageId::new("rust"),
        Some(ServerConfig {
            id: "rust-analyzer".into(),
            command: fake_server(),
            args: args.iter().map(|a| (*a).to_owned()).collect(),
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
    // TypeScript's own server is turned off: these tests use it as a
    // highlighted language with no service.
    options
        .server_overrides
        .push((LanguageId::new("typescript"), None));
    Ide::new(options)
}

fn poll_until(ide: &mut Ide, mut done: impl FnMut(&mut Ide, &[IdeEvent]) -> bool) -> Vec<IdeEvent> {
    let deadline = Instant::now() + Duration::from_secs(10);
    let mut all = Vec::new();
    while Instant::now() < deadline {
        let events = ide.poll(Instant::now());
        all.extend(events.iter().cloned());
        if done(ide, &events) {
            return all;
        }
        std::thread::sleep(Duration::from_millis(5));
    }
    panic!("timed out; events so far: {all:?}");
}

/// Highlights for `lines` once the syntax worker has caught up.
fn spans(
    ide: &mut Ide,
    id: DocumentId,
    lines: Range<usize>,
) -> Vec<(Range<usize>, HighlightClass)> {
    ide.syntax_spans(id, lines.clone()); // requests the window
    assert!(
        ide.wait_for_syntax(Duration::from_secs(10)),
        "syntax worker idle"
    );
    ide.syntax_spans(id, lines)
}

fn type_text(ide: &mut Ide, id: DocumentId, text: &str) {
    for ch in text.chars() {
        ide.edit(id, EditCommand::Type(ch.to_string()));
    }
}

#[test]
fn restricted_workspace_edits_and_highlights_without_starting_servers() {
    let f = fixture();
    let mut ide = ide(&f);
    ide.open_workspace(&f.root).unwrap();
    assert_eq!(
        ide.services_spawned(),
        0,
        "opening a workspace starts nothing"
    );

    let main = ide.open_file(&f.root.join("src/main.rs")).unwrap();
    assert_eq!(
        ide.services_spawned(),
        0,
        "untrusted workspaces never start servers"
    );
    assert!(matches!(
        ide.language_status(main).semantic,
        SemanticStatus::RestrictedWorkspace { .. }
    ));
    let spans = spans(&mut ide, main, 0..3);
    assert!(
        spans
            .iter()
            .any(|(_, class)| *class == HighlightClass::Keyword)
    );
    assert!(
        ide.capabilities(main)
            .syntax
            .contains(Capability::SyntaxHighlighting)
    );
    assert!(
        ide.goto_definition(main)
            .unwrap_err()
            .contains("restricted")
    );

    // Plain editing and saving still work.
    ide.move_caret(main, Movement::DocumentEnd, false);
    type_text(&mut ide, main, "// edited");
    assert!(ide.document(main).unwrap().is_dirty());
    ide.save(main).unwrap();
    assert!(!ide.document(main).unwrap().is_dirty());
    assert!(
        fs::read_to_string(f.root.join("src/main.rs"))
            .unwrap()
            .ends_with("// edited")
    );
}

#[test]
fn each_cargo_workspace_gets_one_server_rooted_at_it() {
    let f = fixture();
    let write = |rel: &str, text: &str| {
        let path = f.root.join(rel);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, text).unwrap();
    };
    // `engine` is a two-member Cargo workspace; `tools/cli` stands alone.
    write(
        "engine/Cargo.toml",
        "[workspace]\nmembers = [\"core\", \"io\"]\n",
    );
    write("engine/core/Cargo.toml", "[package]\nname = \"core\"\n");
    write("engine/core/src/lib.rs", "pub fn a() {}\n");
    write("engine/io/Cargo.toml", "[package]\nname = \"io\"\n");
    write("engine/io/src/lib.rs", "pub fn b() {}\n");
    write("tools/cli/Cargo.toml", "[package]\nname = \"cli\"\n");
    write("tools/cli/src/main.rs", "fn main() {}\n");
    let mut ide = ide(&f);
    ide.open_workspace(&f.root).unwrap();
    ide.set_workspace_trust(true).unwrap();

    let core = ide
        .open_file(&f.root.join("engine/core/src/lib.rs"))
        .unwrap();
    let io = ide.open_file(&f.root.join("engine/io/src/lib.rs")).unwrap();
    let cli = ide
        .open_file(&f.root.join("tools/cli/src/main.rs"))
        .unwrap();
    let loose = ide.open_file(&f.root.join("src/lib.rs")).unwrap();
    poll_until(&mut ide, |ide, _| {
        [core, io, cli, loose]
            .iter()
            .all(|d| ide.service_root_of(*d).is_some())
    });
    let root = |ide: &Ide, d| ide.service_root_of(d).unwrap().to_path_buf();
    let canonical = ide_core::workspace::canonicalize(&f.root).unwrap();
    assert_eq!(root(&ide, core), canonical.join("engine"));
    assert_eq!(root(&ide, io), canonical.join("engine"), "members share");
    assert_eq!(root(&ide, cli), canonical.join("tools/cli"));
    assert_eq!(root(&ide, loose), canonical, "outside any project");
    assert_eq!(
        ide.services_spawned(),
        3,
        "one server per root, not per file"
    );
}

#[test]
fn trusted_workspace_shares_one_server_and_supports_diagnostics_and_definition() {
    let f = fixture();
    let mut ide = ide(&f);
    ide.open_workspace(&f.root).unwrap();
    ide.set_workspace_trust(true).unwrap();

    let ts = ide.open_file(&f.root.join("app.ts")).unwrap();
    assert_eq!(
        ide.services_spawned(),
        0,
        "TypeScript's server is turned off here"
    );
    assert_eq!(ide.language_status(ts).semantic, SemanticStatus::NoServer);
    assert!(
        !spans(&mut ide, ts, 0..1).is_empty(),
        "TypeScript is highlighted"
    );

    let main = ide.open_file(&f.root.join("src/main.rs")).unwrap();
    let lib = ide.open_file(&f.root.join("src/lib.rs")).unwrap();
    // The server root comes from project discovery, so it starts once
    // discovery has finished.
    poll_until(&mut ide, |ide, _| ide.services_spawned() > 0);
    assert_eq!(
        ide.services_spawned(),
        1,
        "one rust service for both documents"
    );
    poll_until(&mut ide, |ide, _| {
        matches!(
            ide.language_status(main).semantic,
            SemanticStatus::Service {
                state: ServiceState::Running,
                ..
            }
        )
    });
    assert!(
        ide.capabilities(main)
            .semantic
            .contains(Capability::Definition)
    );

    // Type an error marker; the fake server reports it at the right place.
    ide.set_selection(
        main,
        Selection::caret(
            ide.document(main)
                .unwrap()
                .text
                .position_to_char(TextPosition::new(1, 13)),
        ),
    );
    type_text(&mut ide, main, " ERROR");
    poll_until(&mut ide, |ide, _| {
        !ide.document(main).unwrap().diagnostics.is_empty()
    });
    let doc = ide.document(main).unwrap();
    assert_eq!(
        doc.text.slice_to_string(doc.diagnostics[0].range.clone()),
        "ERROR"
    );
    assert_eq!(ide.decorations(main, 0..3).len(), 1);

    // Go to definition of `helper` jumps into lib.rs.
    ide.set_selection(
        main,
        Selection::caret(
            ide.document(main)
                .unwrap()
                .text
                .position_to_char(TextPosition::new(1, 6)),
        ),
    );
    ide.goto_definition(main).unwrap();
    let events = poll_until(&mut ide, |_, events| {
        events.iter().any(|e| matches!(e, IdeEvent::Navigate(_)))
    });
    assert!(events.contains(&IdeEvent::Navigate(lib)));
    assert_eq!(ide.caret_display(lib), Some((1, 8)));

    // Revoking trust stops the service and clears semantic results.
    ide.set_workspace_trust(false).unwrap();
    assert!(ide.document(main).unwrap().diagnostics.is_empty());
    poll_until(&mut ide, |ide, _| ide.service_pids().is_empty());
}

#[test]
fn missing_language_server_degrades_gracefully() {
    let f = fixture();
    let mut options = IdeOptions::new(ConfigPaths::at(&f.config));
    options.server_overrides = vec![(
        LanguageId::new("rust"),
        Some(ServerConfig {
            id: "rust-analyzer".into(),
            command: PathBuf::from("no-such-language-server-xyz"),
            args: Vec::new(),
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
    ide.open_workspace(&f.root).unwrap();
    ide.set_workspace_trust(true).unwrap();
    let main = ide.open_file(&f.root.join("src/main.rs")).unwrap();
    let lib = ide.open_file(&f.root.join("src/lib.rs")).unwrap();
    // The server is started off the calling thread, so the failure is
    // reported through `poll`.
    let events = poll_until(&mut ide, |_, events| {
        events.iter().any(|e| matches!(e, IdeEvent::Notice(_)))
    });
    std::thread::sleep(Duration::from_millis(100));
    let later = ide.poll(Instant::now());
    let notices: Vec<_> = events
        .iter()
        .chain(&later)
        .filter_map(|e| match e {
            IdeEvent::Notice(n) => Some(n.clone()),
            _ => None,
        })
        .collect();
    assert_eq!(notices.len(), 1, "reported once, not per file: {notices:?}");
    assert!(notices[0].text().contains("not found"));
    assert!(!spans(&mut ide, lib, 0..1).is_empty());
    type_text(&mut ide, main, "x");
    assert!(ide.document(main).unwrap().is_dirty());
}

#[test]
fn profile_can_disable_language_servers_without_blocking_files() {
    let f = fixture();
    fs::create_dir_all(f.config.join("profiles")).unwrap();
    fs::write(
        f.config.join("profiles/quiet.toml"),
        "id = \"quiet\"\nname = \"Quiet\"\ntheme = \"builtin.light\"\n[languages]\nservers = []\n",
    )
    .unwrap();
    let mut options = IdeOptions::new(ConfigPaths::at(&f.config));
    options.profile = Some("quiet".into());
    let mut ide = Ide::new(options);
    assert_eq!(ide.theme().id, "builtin.light");
    ide.open_workspace(&f.root).unwrap();
    ide.set_workspace_trust(true).unwrap();
    let main = ide.open_file(&f.root.join("src/main.rs")).unwrap();
    let ts = ide.open_file(&f.root.join("app.ts")).unwrap();
    assert_eq!(ide.services_spawned(), 0);
    assert!(matches!(
        ide.language_status(main).semantic,
        SemanticStatus::DisabledByProfile { .. }
    ));
    assert!(
        !spans(&mut ide, ts, 0..1).is_empty(),
        "polyglot editing still works"
    );
}

#[test]
fn never_silently_loses_edits() {
    let f = fixture();
    let mut ide = ide(&f);
    ide.open_workspace(&f.root).unwrap();
    let path = f.root.join("src/lib.rs");
    let lib = ide.open_file(&path).unwrap();
    assert_eq!(ide.open_file(&path).unwrap(), lib, "same file opens once");

    type_text(&mut ide, lib, "// mine\n");
    assert!(
        ide.close_document(lib, false).is_err(),
        "closing a dirty document needs confirmation"
    );
    assert!(matches!(
        ide.open_workspace(&f.root),
        Err(OpenWorkspaceError::UnsavedDocuments)
    ));

    // Someone else edits the file.
    std::thread::sleep(Duration::from_millis(20));
    fs::write(&path, "pub fn helper() { /* theirs */ }\n").unwrap();
    let events = ide.check_external_changes();
    assert_eq!(events.len(), 1);
    assert_eq!(
        ide.document(lib).unwrap().disk_state,
        DiskState::ModifiedOnDisk
    );
    assert!(
        ide.document(lib)
            .unwrap()
            .text
            .text()
            .starts_with("// mine"),
        "buffer untouched"
    );
    let Err(SaveError::Conflict {
        external: Some(theirs),
        ..
    }) = ide.save(lib)
    else {
        panic!("expected a conflict with a readable external version");
    };
    assert!(
        fs::read_to_string(&path).unwrap().contains("theirs"),
        "disk untouched"
    );

    // Explicit overwrite of exactly the version that was reported.
    ide.overwrite(lib, theirs).unwrap();
    assert!(fs::read_to_string(&path).unwrap().starts_with("// mine"));

    // A clean document follows external changes automatically.
    std::thread::sleep(Duration::from_millis(20));
    fs::write(&path, "fn reloaded() {}\n").unwrap();
    ide.check_external_changes();
    assert_eq!(ide.document(lib).unwrap().text.text(), "fn reloaded() {}\n");
    assert!(!ide.document(lib).unwrap().is_dirty());

    // Undo/redo through the session.
    ide.set_selection(lib, Selection::caret(0));
    type_text(&mut ide, lib, "abc");
    ide.undo(lib);
    assert_eq!(ide.document(lib).unwrap().text.text(), "fn reloaded() {}\n");
    ide.redo(lib);
    assert!(ide.document(lib).unwrap().text.text().starts_with("abc"));
    ide.close_document(lib, true).unwrap();
    assert!(ide.document(lib).is_none());
}

#[test]
fn unsupported_files_are_refused_with_a_reason() {
    let f = fixture();
    let mut ide = ide(&f);
    ide.open_workspace(&f.root).unwrap();
    fs::write(
        f.root.join("image.png"),
        [0x89u8, b'P', b'N', b'G', 0, 0, 1],
    )
    .unwrap();
    let err = ide.open_file(&f.root.join("image.png")).unwrap_err();
    assert!(err.to_string().contains("binary"));
    let err = ide.open_file(&f.root.join("missing.rs")).unwrap_err();
    assert!(err.to_string().contains("missing.rs"));
}

#[test]
fn bundled_extensions_contribute_decorations_commands_and_themes() {
    let f = fixture();
    let mut ide = ide(&f);
    ide.open_workspace(&f.root).unwrap();
    let lib = ide.open_file(&f.root.join("src/lib.rs")).unwrap();

    let decorations = ide.decorations(lib, 0..2);
    assert_eq!(decorations.len(), 1);
    let doc = ide.document(lib).unwrap();
    assert_eq!(
        doc.text.slice_to_string(decorations[0].range.clone()),
        "TODO"
    );

    let command = "sorite.todo-highlights/insert-todo";
    assert!(ide.commands().get(command).is_some());
    ide.set_selection(lib, Selection::caret(0));
    assert_eq!(
        ide.execute_command(command, Some(lib)).unwrap(),
        CommandOutcome::Done
    );
    assert!(
        ide.document(lib)
            .unwrap()
            .text
            .text()
            .starts_with("// TODO: ")
    );
    assert_eq!(
        ide.execute_command("file.openFolder", Some(lib)).unwrap(),
        CommandOutcome::NotHandledByCore
    );

    // Themes from an extension, persisted to settings.
    ide.set_theme("sorite.solarized/dark").unwrap();
    assert_eq!(ide.theme().label, "Solarized Dark");
    ide.toggle_theme();
    assert_eq!(ide.theme().id, "builtin.light");

    // Disabling removes every contribution and persists.
    ide.set_extension_enabled("sorite.todo-highlights", false)
        .unwrap();
    assert!(ide.decorations(lib, 0..3).is_empty());
    assert!(ide.commands().get(command).is_none());
    drop(ide);
    let ide = self::ide(&f);
    assert!(
        ide.commands().get(command).is_none(),
        "disabled state persisted"
    );
    assert_eq!(ide.theme().id, "builtin.light", "theme choice persisted");
}

#[test]
fn user_extensions_are_discovered_from_the_config_directory() {
    let f = fixture();
    let ext = f.config.join("extensions/my-lang");
    fs::create_dir_all(&ext).unwrap();
    fs::write(
        ext.join("extension.toml"),
        r#"
manifest_version = 1
id = "me.mylang"
name = "My language"
version = "1.0.0"
engine = "^0.1"

[[contributes.languages]]
id = "mylang"
name = "MyLang"
extensions = ["myl"]
grammar = "javascript"
"#,
    )
    .unwrap();
    fs::write(f.root.join("x.myl"), "const x = 1;\n").unwrap();
    let mut ide = ide(&f);
    ide.open_workspace(&f.root).unwrap();
    let id = ide.open_file(&f.root.join("x.myl")).unwrap();
    assert_eq!(ide.document(id).unwrap().language.as_str(), "mylang");
    assert!(
        spans(&mut ide, id, 0..1)
            .iter()
            .any(|(_, c)| *c == HighlightClass::Keyword)
    );
}

#[test]
fn files_outside_the_workspace_do_not_start_services() {
    let f = fixture();
    let outside = f.root.parent().unwrap().join("outside.rs");
    fs::write(&outside, "fn x() {}\n").unwrap();
    let mut ide = ide(&f);
    ide.open_workspace(&f.root).unwrap();
    ide.set_workspace_trust(true).unwrap();
    let id = ide.open_file(&outside).unwrap();
    assert_eq!(
        ide.language_status(id).semantic,
        SemanticStatus::OutsideWorkspace
    );
    assert_eq!(ide.services_spawned(), 0);
}

/// Real rust-analyzer, when installed. Opt-in because CI must not depend on
/// a developer's toolchain: `cargo test -p ide-core -- --ignored real_rust_analyzer`.
#[test]
#[ignore = "requires rust-analyzer on PATH"]
fn real_rust_analyzer_reports_diagnostics_and_definitions() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("demo");
    fs::create_dir_all(root.join("src")).unwrap();
    fs::write(
        root.join("Cargo.toml"),
        "[package]\nname = \"demo\"\nversion = \"0.1.0\"\nedition = \"2021\"\n",
    )
    .unwrap();
    fs::write(
        root.join("src/main.rs"),
        "fn helper() -> u32 { 1 }\nfn main() {\n    let x: u32 = helper();\n    let y: String = x;\n}\n",
    )
    .unwrap();
    let mut ide = Ide::new(IdeOptions::new(ConfigPaths::at(dir.path().join("config"))));
    ide.open_workspace(&root).unwrap();
    ide.set_workspace_trust(true).unwrap();
    let main = ide.open_file(&root.join("src/main.rs")).unwrap();
    let deadline = Instant::now() + Duration::from_secs(120);
    while ide.document(main).unwrap().diagnostics.is_empty() {
        assert!(
            Instant::now() < deadline,
            "no diagnostics from rust-analyzer"
        );
        ide.poll(Instant::now());
        std::thread::sleep(Duration::from_millis(50));
    }
    let doc = ide.document(main).unwrap();
    let diagnostic = &doc.diagnostics[0];
    eprintln!(
        "diagnostic: {:?} {:?}",
        doc.text.slice_to_string(diagnostic.range.clone()),
        diagnostic.message
    );
    assert!(doc.text.char_to_position(diagnostic.range.start).line == 3);

    ide.set_selection(
        main,
        Selection::caret(doc.text.position_to_char(TextPosition::new(2, 18))),
    );
    let started = Instant::now();
    loop {
        ide.goto_definition(main).unwrap();
        let mut navigated = false;
        let wait = Instant::now() + Duration::from_secs(10);
        while Instant::now() < wait && !navigated {
            for event in ide.poll(Instant::now()) {
                navigated |= event == IdeEvent::Navigate(main);
            }
            std::thread::sleep(Duration::from_millis(20));
        }
        if navigated && ide.caret_display(main) == Some((1, 4)) {
            break;
        }
        assert!(
            started.elapsed() < Duration::from_secs(60),
            "definition never resolved"
        );
    }
}

#[test]
fn files_over_the_syntax_limit_open_as_plain_text() {
    let f = fixture();
    let big = f.root.join("generated.rs");
    let line = "pub const VALUE: u32 = 1; // generated\n";
    fs::write(
        &big,
        line.repeat(ide_core::languages::syntax::MAX_SYNTAX_BYTES / line.len() + 10),
    )
    .unwrap();
    let mut ide = ide(&f);
    ide.open_workspace(&f.root).unwrap();
    let id = ide.open_file(&big).unwrap();
    let status = ide.language_status(id);
    assert!(status.syntax_too_large);
    assert_eq!(status.grammar, None);
    assert!(spans(&mut ide, id, 0..10).is_empty());
    ide.move_caret(id, Movement::DocumentEnd, false);
    type_text(&mut ide, id, "// still editable");
    assert!(ide.document(id).unwrap().is_dirty());
}

#[test]
fn typing_never_parses_on_the_calling_thread_and_catches_up() {
    let f = fixture();
    // Near the syntax limit; invalid edits at the top force large reparses.
    let path = f.root.join("big.rs");
    let unit = "pub fn item() -> u32 { let value = 1 + 2; value * 3 }\n";
    fs::write(&path, unit.repeat(900_000 / unit.len())).unwrap();
    let mut ide = ide(&f);
    ide.open_workspace(&f.root).unwrap();
    let id = ide.open_file(&path).unwrap();
    for _ in 0..50 {
        ide.edit(id, EditCommand::Type("x".into()));
        ide.edit(id, EditCommand::Type(" ".into()));
        // Old highlights stay usable (shifted) while the worker parses.
        let _ = ide.syntax_spans(id, 0..5);
    }
    assert!(ide.wait_for_syntax(Duration::from_secs(30)));
    assert!(!ide.has_pending_syntax());
    let incremental = spans(&mut ide, id, 0..5);
    assert!(!incremental.is_empty(), "highlighting is current");

    // Same text parsed from scratch gives the same highlights.
    let copy = f.root.join("copy.rs");
    fs::write(&copy, ide.document(id).unwrap().text.text()).unwrap();
    let fresh = ide.open_file(&copy).unwrap();
    assert_eq!(spans(&mut ide, fresh, 0..5), incremental);
}

fn plain_ide(fixture: &Fixture) -> Ide {
    Ide::new(IdeOptions::new(ConfigPaths::at(&fixture.config)))
}

#[test]
fn stale_acknowledgement_does_not_overwrite_a_newer_external_version() {
    let f = fixture();
    let mut ide = plain_ide(&f);
    let path = f.root.join("app.ts");
    let doc = ide.open_file(&path).unwrap();
    type_text(&mut ide, doc, "// mine\n");
    fs::write(&path, "// theirs v1\n").unwrap();
    let Err(SaveError::Conflict {
        external: Some(v1), ..
    }) = ide.save(doc)
    else {
        panic!("expected conflict");
    };
    fs::write(&path, "// theirs v2, written after the user looked\n").unwrap();
    assert!(matches!(
        ide.overwrite(doc, v1),
        Err(SaveError::Conflict { .. })
    ));
    assert!(fs::read_to_string(&path).unwrap().contains("v2"));
    assert!(ide.document(doc).unwrap().is_dirty(), "still unsaved");

    // Keep mine acknowledges the version that was last reported (v2).
    ide.keep_buffer_over_disk(doc);
    ide.save(doc).unwrap();
    assert!(fs::read_to_string(&path).unwrap().starts_with("// mine"));
    assert!(!ide.document(doc).unwrap().is_dirty());
}

#[test]
fn deleted_and_inaccessible_files_are_distinguished() {
    let f = fixture();
    let mut ide = plain_ide(&f);
    let lib = ide.open_file(&f.root.join("src/lib.rs")).unwrap();
    let ts = ide.open_file(&f.root.join("app.ts")).unwrap();
    fs::remove_file(f.root.join("app.ts")).unwrap();
    // `src` becomes a file: lib.rs is unreachable, not deleted.
    fs::remove_dir_all(f.root.join("src")).unwrap();
    fs::write(f.root.join("src"), "").unwrap();
    ide.check_external_changes();
    assert_eq!(
        ide.document(ts).unwrap().disk_state,
        DiskState::DeletedOnDisk
    );
    // Windows reports a path under a file as "not found", so there it is
    // treated as deleted; Unix reports it as unreachable (ENOTDIR).
    let expected = if cfg!(windows) {
        DiskState::DeletedOnDisk
    } else {
        DiskState::Inaccessible
    };
    assert_eq!(ide.document(lib).unwrap().disk_state, expected);
    // Reported once.
    assert!(ide.check_external_changes().is_empty());
    // Recreating a deleted file is allowed.
    ide.save(ts).unwrap();
    assert!(f.root.join("app.ts").exists());
}

#[test]
fn failed_reload_keeps_the_dirty_buffer_and_history() {
    let f = fixture();
    let mut ide = plain_ide(&f);
    let path = f.root.join("app.ts");
    let doc = ide.open_file(&path).unwrap();
    type_text(&mut ide, doc, "x");
    let before = ide.document(doc).unwrap().text.text();
    ide.set_max_document_bytes(8);
    fs::write(&path, "// far more than eight bytes\n").unwrap();
    assert!(ide.reload(doc).is_err());
    assert_eq!(ide.document(doc).unwrap().text.text(), before);
    assert!(ide.document(doc).unwrap().is_dirty());
    fs::write(&path, [0u8, 1, 2]).unwrap();
    assert!(ide.reload(doc).is_err(), "binary is rejected");
    assert_eq!(ide.document(doc).unwrap().text.text(), before);
    ide.undo(doc);
    assert_eq!(
        ide.document(doc).unwrap().text.text(),
        "const answer: number = 42;\n",
        "undo history survives a failed reload"
    );

    // A successful reload is clean and starts a new history.
    ide.set_max_document_bytes(usize::MAX);
    fs::write(&path, "let reloaded = 1;\n").unwrap();
    type_text(&mut ide, doc, "y");
    ide.reload(doc).unwrap();
    assert_eq!(
        ide.document(doc).unwrap().text.text(),
        "let reloaded = 1;\n"
    );
    assert!(!ide.document(doc).unwrap().is_dirty());
    ide.undo(doc);
    assert_eq!(
        ide.document(doc).unwrap().text.text(),
        "let reloaded = 1;\n"
    );
}

#[test]
fn crlf_and_bom_round_trip_through_save() {
    let f = fixture();
    let mut ide = plain_ide(&f);
    let path = f.root.join("win.txt");
    fs::write(&path, b"\xEF\xBB\xBFone\r\ntwo\r\n").unwrap();
    let doc = ide.open_file(&path).unwrap();
    ide.set_selection(doc, Selection::caret(0));
    type_text(&mut ide, doc, "zero\n");
    ide.save(doc).unwrap();
    assert_eq!(
        fs::read(&path).unwrap(),
        b"\xEF\xBB\xBFzero\r\none\r\ntwo\r\n"
    );
}

#[test]
fn save_as_moves_the_document_and_never_replaces_existing_files() {
    let f = fixture();
    let mut ide = plain_ide(&f);
    let original = f.root.join("app.ts");
    let doc = ide.open_file(&original).unwrap();
    type_text(&mut ide, doc, "// copy\n");
    assert!(matches!(
        ide.save_as(doc, &f.root.join("src/lib.rs")),
        Err(SaveError::Unsafe { .. })
    ));
    let copy = f.root.join("copy.rs");
    ide.save_as(doc, &copy).unwrap();
    let d = ide.document(doc).unwrap();
    assert!(d.path.ends_with("copy.rs"));
    assert_eq!(d.language.as_str(), "rust");
    assert!(!d.is_dirty());
    assert!(fs::read_to_string(&copy).unwrap().starts_with("// copy"));
    assert_eq!(
        fs::read_to_string(&original).unwrap(),
        "const answer: number = 42;\n",
        "original untouched"
    );
}

#[test]
fn compare_reads_the_disk_version() {
    let f = fixture();
    let mut ide = plain_ide(&f);
    let path = f.root.join("app.ts");
    let doc = ide.open_file(&path).unwrap();
    fs::write(&path, "theirs\n").unwrap();
    assert_eq!(ide.disk_text(doc).unwrap(), "theirs\n");
}

#[cfg(unix)]
#[test]
fn files_opened_through_a_link_save_to_the_pinned_target() {
    let f = fixture();
    let mut ide = plain_ide(&f);
    let target = f.root.join("app.ts");
    let link = f.root.join("link.ts");
    std::os::unix::fs::symlink(&target, &link).unwrap();
    let doc = ide.open_file(&link).unwrap();
    assert_eq!(
        ide.document(doc).unwrap().path,
        ide_core::workspace::canonicalize(&target).unwrap()
    );
    type_text(&mut ide, doc, "// via link\n");
    ide.save(doc).unwrap();
    assert!(fs::symlink_metadata(&link).unwrap().is_symlink());
    assert!(
        fs::read_to_string(&target)
            .unwrap()
            .starts_with("// via link")
    );

    // If the pinned target is later swapped for a link, saving is refused.
    let sentinel = f.root.join("sentinel");
    fs::write(&sentinel, "untouched").unwrap();
    fs::remove_file(&target).unwrap();
    std::os::unix::fs::symlink(&sentinel, &target).unwrap();
    type_text(&mut ide, doc, "more");
    assert!(matches!(ide.save(doc), Err(SaveError::Unsafe { .. })));
    assert_eq!(fs::read_to_string(&sentinel).unwrap(), "untouched");
}

/// A parent folder holding the fixture project and a sibling project.
fn nested_fixture() -> (Fixture, PathBuf, PathBuf) {
    let f = fixture();
    let parent = f.root.parent().unwrap().join("work");
    let child = parent.join("vendor");
    let sibling = parent.join("app");
    for dir in [&child, &sibling] {
        fs::create_dir_all(dir.join("src")).unwrap();
        fs::write(dir.join("src/main.rs"), "fn main() {}\n").unwrap();
    }
    (f, child, sibling)
}

fn ws_trusted(ide: &Ide) -> bool {
    ide.workspace().unwrap().trust().is_trusted()
}

#[test]
fn child_restriction_overrides_parent_trust_across_restarts() {
    let (f, child, sibling) = nested_fixture();
    let parent = child.parent().unwrap().to_path_buf();
    let mut ide = ide(&f);
    ide.open_workspace(&parent).unwrap();
    ide.set_workspace_trust(true).unwrap();
    ide.open_workspace(&child).unwrap();
    assert!(ws_trusted(&ide), "inherited");
    assert!(matches!(
        ide.workspace_permission(Permission::WorkspaceExecution)
            .unwrap()
            .source,
        DecisionSource::Inherited(_)
    ));
    ide.set_workspace_trust(false).unwrap();
    assert!(!ws_trusted(&ide));

    // Restart: a new session reads the stored decisions.
    let mut ide = self::ide(&f);
    ide.open_workspace(&child).unwrap();
    assert!(!ws_trusted(&ide), "child stays restricted");
    let main = ide.open_file(&child.join("src/main.rs")).unwrap();
    assert_eq!(ide.services_spawned(), 0, "no process in restricted child");
    assert!(matches!(
        ide.language_status(main).semantic,
        SemanticStatus::RestrictedWorkspace { .. }
    ));
    ide.open_workspace(&sibling).unwrap();
    assert!(ws_trusted(&ide), "sibling unaffected");

    // Deliberate regrant of the child.
    ide.open_workspace(&child).unwrap();
    ide.set_workspace_trust(true).unwrap();
    assert_eq!(
        ide.workspace_permission(Permission::WorkspaceExecution)
            .unwrap()
            .source,
        DecisionSource::Explicit
    );
    let mut ide = self::ide(&f);
    ide.open_workspace(&child).unwrap();
    assert!(ws_trusted(&ide));
}

#[cfg(unix)]
#[test]
fn trust_follows_the_canonical_folder_not_a_link_alias() {
    let f = fixture();
    let alias = f.root.parent().unwrap().join("alias");
    std::os::unix::fs::symlink(&f.root, &alias).unwrap();
    let mut ide = ide(&f);
    ide.open_workspace(&alias).unwrap();
    ide.set_workspace_trust(true).unwrap();
    ide.open_workspace(&f.root).unwrap();
    assert!(ws_trusted(&ide), "same folder through its real path");
    // The link's own lexical path is not a trust root.
    let text = fs::read_to_string(f.config.join("trust.toml")).unwrap();
    assert!(!text.contains("alias"), "{text}");
}

#[test]
fn old_trust_files_are_migrated_and_corrupt_ones_fail_closed() {
    let f = fixture();
    fs::create_dir_all(&f.config).unwrap();
    let root = ide_core::workspace::canonicalize(&f.root).unwrap();
    let v1 = format!("trusted = [{:?}]\n", root.display().to_string());
    fs::write(f.config.join("trust.toml"), v1).unwrap();
    let mut ide = ide(&f);
    ide.open_workspace(&f.root).unwrap();
    assert!(ws_trusted(&ide), "version 1 grant honoured");

    fs::write(f.config.join("trust.toml"), "version = 99\n").unwrap();
    let mut ide = self::ide(&f);
    assert!(ide.trust_unavailable_reason().is_some());
    ide.open_workspace(&f.root).unwrap();
    assert!(!ws_trusted(&ide));
    assert!(ide.set_workspace_trust(true).is_err(), "grant refused");
    assert!(!ws_trusted(&ide));
    assert!(ide.authorize(Permission::ExternalSharing).is_err());
    assert_eq!(
        fs::read_to_string(f.config.join("trust.toml")).unwrap(),
        "version = 99\n",
        "broken file left for the user to inspect"
    );
}

#[test]
fn failed_grant_is_not_trusted_but_failed_revoke_still_stops_servers() {
    let f = fixture();
    let mut ide = ide(&f);
    ide.open_workspace(&f.root).unwrap();
    ide.set_workspace_trust(true).unwrap();
    let main = ide.open_file(&f.root.join("src/main.rs")).unwrap();
    poll_until(&mut ide, |ide, _| !ide.service_pids().is_empty());
    let auth = ide.authorize(Permission::WorkspaceExecution).unwrap();

    // Make the trust file unwritable: its lock file becomes a folder, so
    // the read-modify-write cannot start. (Not by deleting the whole
    // configuration folder: it also holds the workspace's index store,
    // which the indexing coordinator keeps open, and Windows refuses to
    // delete an open file.)
    let lock = f.config.join("trust.lock");
    let _ = fs::remove_file(&lock);
    fs::create_dir(&lock).unwrap();
    let err = ide.set_workspace_trust(false).unwrap_err();
    assert!(err.contains("restart"), "{err}");
    assert!(!ws_trusted(&ide), "revocation applied");
    assert!(!ide.is_authorized(&auth), "earlier authorisation invalid");
    assert!(ide.document(main).unwrap().diagnostics.is_empty());
    poll_until(&mut ide, |ide, _| ide.service_pids().is_empty());

    assert!(ide.set_workspace_trust(true).is_err());
    assert!(!ws_trusted(&ide), "unsaved grant is not trust");
    assert_eq!(ide.service_pids().len(), 0);
}

#[test]
fn revocation_drops_late_results_and_invalidates_authorisations() {
    let f = fixture();
    let mut ide = ide(&f);
    ide.open_workspace(&f.root).unwrap();
    ide.set_workspace_trust(true).unwrap();
    let main = ide.open_file(&f.root.join("src/main.rs")).unwrap();
    poll_until(&mut ide, |ide, _| {
        matches!(
            ide.language_status(main).semantic,
            SemanticStatus::Service {
                state: ServiceState::Running,
                ..
            }
        )
    });
    let auth = ide.authorize(Permission::WorkspaceExecution).unwrap();
    assert!(ide.is_authorized(&auth));
    // Ask for something, then revoke before the answer is applied.
    type_text(&mut ide, main, "ERROR ");
    ide.goto_definition(main).unwrap();
    ide.set_workspace_trust(false).unwrap();
    assert!(!ide.is_authorized(&auth));
    let deadline = Instant::now() + Duration::from_millis(500);
    while Instant::now() < deadline {
        for event in ide.poll(Instant::now()) {
            assert!(
                !matches!(event, IdeEvent::Navigate(_)),
                "late definition applied"
            );
        }
        assert!(
            ide.document(main).unwrap().diagnostics.is_empty(),
            "late diagnostics applied"
        );
        std::thread::sleep(Duration::from_millis(10));
    }
    poll_until(&mut ide, |ide, _| ide.service_pids().is_empty());

    // Regrant: a fresh authorisation, not the old one.
    ide.set_workspace_trust(true).unwrap();
    assert!(!ide.is_authorized(&auth));
    assert!(ide.authorize(Permission::WorkspaceExecution).is_ok());

    // Switching workspace also invalidates.
    let auth = ide.authorize(Permission::WorkspaceExecution).unwrap();
    ide.close_document(main, true).unwrap();
    ide.open_workspace(f.root.join("src").as_path()).unwrap();
    assert!(!ide.is_authorized(&auth));
}

#[test]
fn sharing_is_a_separate_permission() {
    let f = fixture();
    let mut ide = plain_ide(&f);
    ide.open_workspace(&f.root).unwrap();
    let auth = ide.authorize(Permission::ExternalSharing).unwrap();
    assert!(
        ide.authorize(Permission::WorkspaceExecution).is_err(),
        "restricted by default"
    );
    ide.set_workspace_sharing(false).unwrap();
    assert!(!ide.is_authorized(&auth));
    assert!(ide.authorize(Permission::ExternalSharing).is_err());
    assert!(!ws_trusted(&ide), "execution unchanged");
    let mut ide = plain_ide(&f);
    ide.open_workspace(&f.root).unwrap();
    assert!(
        ide.authorize(Permission::ExternalSharing).is_err(),
        "persisted"
    );
}

#[test]
fn switching_workspace_stops_services_without_blocking() {
    let f = fixture();
    // It never ends by itself: a switch that waited for it would return
    // only once it was killed.
    let mut ide = ide_with_server(&f, &["--ignore-shutdown"]);
    ide.open_workspace(&f.root).unwrap();
    ide.set_workspace_trust(true).unwrap();
    let main = ide.open_file(&f.root.join("src/main.rs")).unwrap();
    poll_until(&mut ide, |ide, _| !ide.service_pids().is_empty());
    ide.close_document(main, false).unwrap();
    let other = f.root.parent().unwrap().join("other");
    fs::create_dir_all(&other).unwrap();
    ide.open_workspace(&other).unwrap();
    assert!(
        !ide.service_pids().is_empty(),
        "switch returned without waiting for the server"
    );
    poll_until(&mut ide, |ide, _| ide.service_pids().is_empty());
    assert!(
        ide.service_statuses().is_empty() || ide.service_statuses().iter().all(|s| s.pid.is_none())
    );
}

#[test]
fn expand_selection_follows_the_syntax_tree_and_shrink_retraces_it() {
    let f = fixture();
    let mut ide = ide(&f);
    // TypeScript has a grammar and, in these tests, no server: the
    // syntax worker alone answers.
    let id = ide.open_file(&f.root.join("app.ts")).unwrap();
    spans(&mut ide, id, 0..1);
    // "const answer: number = 42;": the caret inside `answer`.
    ide.set_selection(id, Selection::caret(8));
    let mut grown = Vec::new();
    for _ in 0..3 {
        let before = ide.document(id).unwrap().selection;
        ide.expand_selection(id).unwrap();
        poll_until(&mut ide, |ide, _| {
            ide.document(id).unwrap().selection != before
        });
        let s = ide.document(id).unwrap().selection;
        grown.push((s.start(), s.end()));
    }
    assert_eq!(
        grown,
        [(6, 12), (6, 25), (0, 26)],
        "identifier, declarator, declaration"
    );

    ide.shrink_selection(id).unwrap();
    let s = ide.document(id).unwrap().selection;
    assert_eq!((s.start(), s.end()), (6, 25));
    ide.shrink_selection(id).unwrap();
    ide.shrink_selection(id).unwrap();
    assert_eq!(ide.document(id).unwrap().selection, Selection::caret(8));

    // A selection moved by hand starts a new history.
    ide.expand_selection(id).unwrap();
    poll_until(&mut ide, |ide, _| {
        ide.document(id).unwrap().selection != Selection::caret(8)
    });
    ide.set_selection(id, Selection::caret(0));
    ide.shrink_selection(id).unwrap();
    assert_eq!(ide.document(id).unwrap().selection, Selection::caret(0));

    // An edit made after the request drops the late answer.
    ide.set_selection(id, Selection::caret(8));
    ide.expand_selection(id).unwrap();
    ide.edit(id, EditCommand::Type("x".into()));
    let after = ide.document(id).unwrap().selection;
    assert!(ide.wait_for_syntax(Duration::from_secs(10)));
    for _ in 0..20 {
        ide.poll(Instant::now());
        std::thread::sleep(Duration::from_millis(5));
    }
    assert_eq!(ide.document(id).unwrap().selection, after);
}

#[test]
fn expand_selection_without_any_structure_says_why() {
    let f = fixture();
    let mut ide = ide(&f);
    let path = f.root.join("notes.unknownext");
    fs::write(&path, "plain words\n").unwrap();
    let id = ide.open_file(&path).unwrap();
    let err = ide.expand_selection(id).unwrap_err();
    assert!(err.contains("no grammar"), "{err}");
}

#[test]
fn expand_selection_takes_the_servers_smaller_step_when_it_offers_one() {
    let f = fixture();
    let mut options = IdeOptions::new(ConfigPaths::at(&f.config));
    options.server_overrides = vec![(
        LanguageId::new("rust"),
        Some(ServerConfig {
            id: "rust-analyzer".into(),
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
    )];
    let mut ide = Ide::new(options);
    ide.open_workspace(&f.root).unwrap();
    ide.set_workspace_trust(true).unwrap();
    let main = ide.open_file(&f.root.join("src/main.rs")).unwrap();
    poll_until(&mut ide, |ide, _| {
        matches!(
            ide.language_status(main).semantic,
            SemanticStatus::Service {
                state: ServiceState::Running,
                ..
            }
        )
    });
    spans(&mut ide, main, 0..3);
    // "fn main() {\n    helper();": the caret inside `helper` (16..22).
    // The fake server's first step is the one character after the caret,
    // smaller than the identifier the tree offers.
    ide.set_selection(main, Selection::caret(18));
    let mut grown = Vec::new();
    for _ in 0..2 {
        let before = ide.document(main).unwrap().selection;
        ide.expand_selection(main).unwrap();
        poll_until(&mut ide, |ide, _| {
            ide.document(main).unwrap().selection != before
        });
        let s = ide.document(main).unwrap().selection;
        grown.push((s.start(), s.end()));
    }
    assert_eq!(
        grown,
        [(18, 19), (16, 22)],
        "server step, then the identifier both offer"
    );
}

/// P4-023 large-document mode: a file over the line (or byte) limit opens
/// and edits, but its language server is not given the text, the status
/// says so, and semantic requests explain why; a small file beside it is
/// served as before.
#[test]
fn large_documents_edit_but_are_not_given_to_the_language_server() {
    let f = fixture();
    let lines = ide_core::text::LARGE_DOCUMENT_LINES + 1;
    fs::write(f.root.join("src/big.rs"), "// x\n".repeat(lines)).unwrap();
    let mut ide = ide(&f);
    ide.open_workspace(&f.root).unwrap();
    ide.set_workspace_trust(true).unwrap();
    let main = ide.open_file(&f.root.join("src/main.rs")).unwrap();
    poll_until(&mut ide, |ide, _| {
        matches!(
            ide.language_status(main).semantic,
            SemanticStatus::Service {
                state: ServiceState::Running,
                ..
            }
        )
    });
    let big = ide.open_file(&f.root.join("src/big.rs")).unwrap();
    assert!(ide.document(big).unwrap().is_large());
    assert!(!ide.document(main).unwrap().is_large());
    assert!(matches!(
        ide.language_status(big).semantic,
        SemanticStatus::LargeDocument { .. }
    ));
    type_text(&mut ide, big, "fn a() {}\n");
    assert!(ide.document(big).unwrap().is_dirty(), "editing works");
    let err = ide.goto_definition(big).unwrap_err();
    assert!(err.contains("large files"), "{err}");
    // Still not given to the server after more polling.
    for _ in 0..5 {
        ide.poll(Instant::now());
    }
    assert!(matches!(
        ide.language_status(big).semantic,
        SemanticStatus::LargeDocument { .. }
    ));
}
