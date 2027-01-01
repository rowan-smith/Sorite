//! Refactoring plans only from complete answers (contract 3.29, the
//! P4-027 checkpoint correction): a language server that runs but is still
//! loading or indexing its project answers a rename from the files it has
//! read so far. Uses the fake server's `--loading` modes, which find a
//! renamed word only in the document asked about until loading ends.

use std::fs;
use std::path::PathBuf;
use std::process::Command;
use std::time::{Duration, Instant};

use ide_core::config::ConfigPaths;
use ide_core::documents::DocumentId;
use ide_core::languages::LanguageId;
use ide_core::languages::lsp::semantic::CompletionTrigger;
use ide_core::languages::lsp::{Readiness, ServerConfig, ServerReadiness, ServiceState};
use ide_core::text::{EditCommand, Selection};
use ide_core::{Ide, IdeEvent, IdeOptions, SemanticStatus};

const MAIN: &str = "fn helper() {}\nfn main() {\n    helper();\n}\n";
const LIB: &str = "pub fn other() { helper(); }\n";

fn status() -> ServerReadiness {
    ServerReadiness::Status {
        method: "experimental/serverStatus".into(),
        pointer: "/quiescent".into(),
        ready: vec![serde_json::Value::Bool(true)],
        busy: vec![serde_json::Value::Bool(false)],
        capability: Some("serverStatusNotification".into()),
    }
}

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
    path
}

struct Fixture {
    _dir: tempfile::TempDir,
    root: PathBuf,
    ide: Ide,
}

fn fixture(args: &[&str], readiness: ServerReadiness) -> Fixture {
    let files = [("src/main.rs", MAIN), ("src/lib.rs", LIB)];
    let settings = "";
    let dir = tempfile::tempdir().unwrap();
    fs::create_dir_all(dir.path().join("config")).unwrap();
    fs::write(dir.path().join("config").join("settings.toml"), settings).unwrap();
    let root = dir.path().join("project");
    fs::create_dir_all(root.join("src")).unwrap();
    for (name, text) in files {
        let path = root.join(name);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, text).unwrap();
    }
    let mut options = IdeOptions::new(ConfigPaths::at(dir.path().join("config")));
    options.server_overrides = vec![(
        LanguageId::new("rust"),
        Some(ServerConfig {
            id: "fake".into(),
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
            readiness,
        }),
    )];
    let mut ide = Ide::new(options);
    ide.open_workspace(&root).unwrap();
    ide.set_workspace_trust(true).unwrap();
    Fixture {
        _dir: dir,
        root,
        ide,
    }
}

fn poll_until(
    ide: &mut Ide,
    what: &str,
    mut done: impl FnMut(&mut Ide, &[IdeEvent]) -> bool,
) -> Vec<IdeEvent> {
    let deadline = Instant::now() + Duration::from_secs(10);
    let mut all = Vec::new();
    while Instant::now() < deadline {
        let events = ide.poll(Instant::now());
        all.extend(events.iter().cloned());
        if done(ide, &events) {
            return all;
        }
        std::thread::sleep(Duration::from_millis(3));
    }
    panic!("timed out waiting for {what}; events: {all:?}");
}

/// Open `name` and wait until its server is running.
fn open(f: &mut Fixture, name: &str) -> DocumentId {
    let id = f.ide.open_file(&f.root.join(name)).unwrap();
    poll_until(&mut f.ide, "the server", |ide, _| {
        matches!(
            ide.language_status(id).semantic,
            SemanticStatus::Service {
                state: ServiceState::Running,
                ..
            }
        )
    });
    id
}

fn caret_after(ide: &mut Ide, id: DocumentId, needle: &str) {
    let doc = ide.document(id).unwrap();
    let byte = doc.text.text().find(needle).expect("needle") + needle.len();
    let offset = doc.text.byte_to_char(byte);
    ide.set_selection(id, Selection::caret(offset));
}

fn type_text(ide: &mut Ide, id: DocumentId, text: &str) {
    for ch in text.chars() {
        ide.edit(id, EditCommand::Type(ch.to_string()));
    }
}

/// The readiness of the server of `id`.
fn readiness(ide: &Ide, id: DocumentId) -> Option<Readiness> {
    ide.document_readiness(id).map(|r| r.state)
}

/// Make the fake server finish (or start) loading by adding its marker to
/// `id`, and wait until Sorite has the server's signal.
fn mark(f: &mut Fixture, id: DocumentId, marker: &str, ready: bool) {
    let end = f.ide.document(id).unwrap().text.len_chars();
    f.ide.set_selection(id, Selection::caret(end));
    type_text(&mut f.ide, id, &format!("// {marker}\n"));
    poll_until(&mut f.ide, marker, |ide, _| {
        readiness(ide, id).is_some_and(|r| r.is_ready() == ready)
    });
}

/// Prepare and run a rename of `helper` in main.rs; the proposal or the
/// notices it produced.
fn rename(f: &mut Fixture, main: DocumentId) -> Result<usize, Vec<String>> {
    caret_after(&mut f.ide, main, "    help");
    f.ide.prepare_rename(main).map_err(|e| vec![e])?;
    poll_until(&mut f.ide, "prepare rename", |ide, _| {
        ide.rename_target().is_some()
    });
    f.ide.rename("assist").map_err(|e| vec![e])?;
    let events = poll_until(&mut f.ide, "rename answer", |_, events| {
        events
            .iter()
            .any(|e| matches!(e, IdeEvent::Review(_) | IdeEvent::Notice(_)))
    });
    let mut notices = Vec::new();
    for event in events {
        match event {
            IdeEvent::Review(p) => return Ok(p.changes.len()),
            IdeEvent::Notice(n) => notices.push(n.text().to_owned()),
            _ => {}
        }
    }
    Err(notices)
}

#[test]
fn a_rename_while_the_server_indexes_is_refused_then_complete_once_it_says_it_is_ready() {
    let mut f = fixture(&["--semantic", "--loading", "status"], status());
    let main = open(&mut f, "src/main.rs");
    let lib = open(&mut f, "src/lib.rs");
    // The process runs: not the same as an index that covers the project.
    assert!(matches!(
        readiness(&f.ide, main),
        Some(Readiness::Loading(_))
    ));
    poll_until(
        &mut f.ide,
        "the server's status",
        |ide, _| matches!(readiness(ide, main), Some(Readiness::Loading(w)) if w.contains("Indexing")),
    );
    let refused = rename(&mut f, main).unwrap_err();
    assert!(refused[0].contains("Cannot rename yet"), "{refused:?}");
    mark(&mut f, lib, "FINISH_LOADING", true);
    assert_eq!(rename(&mut f, main), Ok(2), "both files once indexed");
}

#[test]
fn a_server_that_reports_loading_as_progress_is_not_ready_before_its_load_ends() {
    let progress = ServerReadiness::Progress {
        titles: vec!["Loading workspace".into()],
        first: true,
        project: None,
    };
    let mut f = fixture(&["--semantic", "--loading", "progress"], progress);
    let main = open(&mut f, "src/main.rs");
    let lib = open(&mut f, "src/lib.rs");
    poll_until(
        &mut f.ide,
        "the load progress",
        |ide, _| matches!(readiness(ide, main), Some(Readiness::Loading(w)) if w.contains("Loading workspace")),
    );
    assert!(rename(&mut f, main).unwrap_err()[0].contains("Loading workspace"));
    // Find References answers from what is loaded, and the list says so.
    let notes = |f: &mut Fixture| {
        caret_after(&mut f.ide, main, "    help");
        f.ide.close_locations();
        f.ide.find_references(main).unwrap();
        poll_until(&mut f.ide, "the references", |ide, _| {
            ide.locations().is_some_and(|l| l.searching == 0)
        });
        f.ide.locations().unwrap().partial.clone()
    };
    let while_loading = notes(&mut f);
    assert!(
        matches!(&while_loading[..], [n] if n.starts_with("Some may be missing") && n.contains("Loading workspace")),
        "{while_loading:?}"
    );
    mark(&mut f, lib, "FINISH_LOADING", true);
    assert_eq!(notes(&mut f), Vec::<String>::new());
    assert_eq!(rename(&mut f, main), Ok(2));
    // Loading again (the project changed): refused again. (The marker goes
    // in the other file: lib.rs still says FINISH_LOADING.)
    mark(&mut f, main, "START_LOADING", false);
    assert!(rename(&mut f, main).is_err());
}

/// clangd's case (contract 3.49): a further project is loaded when its
/// first file opens, and until the server says so it answers from what it
/// has. Nothing is planned in between.
#[test]
fn a_further_project_opened_in_a_ready_server_is_awaited() {
    let progress = ServerReadiness::Progress {
        titles: vec!["Loading workspace".into()],
        first: true,
        project: Some(ide_languages::lsp::ProjectOf(|file| {
            file.ancestors()
                .map(|folder| folder.join("project.txt"))
                .find(|path| path.is_file())
        })),
    };
    let mut f = fixture(&["--semantic", "--loading", "progress"], progress);
    fs::create_dir_all(f.root.join("two")).unwrap();
    fs::write(f.root.join("two/project.txt"), "").unwrap();
    fs::write(f.root.join("two/main.rs"), "fn other() {}\n").unwrap();
    let main = open(&mut f, "src/main.rs");
    let lib = open(&mut f, "src/lib.rs");
    mark(&mut f, lib, "FINISH_LOADING", true);
    assert_eq!(rename(&mut f, main), Ok(2));
    // The pretend server says nothing yet, as clangd with a large database.
    let two = open(&mut f, "two/main.rs");
    assert!(
        matches!(readiness(&f.ide, two), Some(Readiness::Loading(w)) if w.contains("project.txt"))
    );
    assert!(rename(&mut f, main).unwrap_err()[0].contains("Cannot rename yet"));
    // Then it reports the load, and ends it.
    mark(&mut f, two, "START_LOADING", false);
    assert!(rename(&mut f, main).is_err());
    mark(&mut f, main, "FINISH_LOADING", true);
    assert!(readiness(&f.ide, two).unwrap().is_ready());
}

/// Pyright's case (contract 3.30): no structured signal, only a log line
/// once it has listed the project. Refused before it; the log line still
/// reaches the output.
#[test]
fn a_server_that_only_logs_when_it_has_listed_the_project_is_not_ready_before() {
    let message = ServerReadiness::Message {
        method: "window/logMessage".into(),
        pointer: "/message".into(),
        patterns: vec!["Found * source file*".into()],
    };
    let mut f = fixture(&["--semantic", "--loading", "log"], message);
    let main = open(&mut f, "src/main.rs");
    let lib = open(&mut f, "src/lib.rs");
    assert!(
        matches!(readiness(&f.ide, main), Some(Readiness::Loading(w)) if w.contains("found the project's files"))
    );
    assert!(rename(&mut f, main).unwrap_err()[0].contains("Cannot rename yet"));
    mark(&mut f, lib, "FINISH_LOADING", true);
    assert_eq!(rename(&mut f, main), Ok(2), "both files once listed");
    let logged = f.ide.output_channels().into_iter().any(|c| {
        f.ide.output_since(&c.id, 0, 1000).is_some_and(|page| {
            page.lines
                .iter()
                .any(|l| l.text.contains("Found 2 source files"))
        })
    });
    assert!(logged, "the readiness message still reaches the output");
}

#[test]
fn an_answer_computed_while_the_server_started_indexing_again_is_not_proposed() {
    let mut f = fixture(
        &["--semantic", "--loading", "status", "--loading-on-rename"],
        status(),
    );
    let main = open(&mut f, "src/main.rs");
    let lib = open(&mut f, "src/lib.rs");
    mark(&mut f, lib, "FINISH_LOADING", true);
    // The server says it is busy again just before it answers, from main.rs
    // only: the partial answer is dropped with the reason, never reviewed.
    let notices = rename(&mut f, main).unwrap_err();
    assert!(
        notices
            .iter()
            .any(|n| n.contains("rename was not used") && n.contains("incomplete")),
        "{notices:?}"
    );
}

#[test]
fn a_server_without_a_readiness_signal_gets_no_project_wide_refactoring() {
    let mut f = fixture(
        &["--semantic", "--loading", "silent"],
        ServerReadiness::Unknown,
    );
    let main = open(&mut f, "src/main.rs");
    assert!(matches!(
        readiness(&f.ide, main),
        Some(Readiness::Unverified(_))
    ));
    let refused = rename(&mut f, main).unwrap_err();
    assert!(refused[0].contains("cannot tell"), "{refused:?}");
    // Other requests are unaffected: references still answer.
    caret_after(&mut f.ide, main, "    help");
    f.ide.find_references(main).unwrap();
    poll_until(&mut f.ide, "references", |ide, _| ide.locations().is_some());
}

#[test]
fn a_restarted_server_must_report_readiness_again() {
    let mut f = fixture(&["--semantic", "--loading", "status"], status());
    let main = open(&mut f, "src/main.rs");
    let lib = open(&mut f, "src/lib.rs");
    mark(&mut f, lib, "FINISH_LOADING", true);
    assert_eq!(rename(&mut f, main), Ok(2));
    f.ide.restart_language_services();
    // The new process starts loading again; its predecessor's readiness
    // does not carry over.
    poll_until(&mut f.ide, "the restarted server", |ide, _| {
        matches!(readiness(ide, main), Some(Readiness::Loading(_)))
            && matches!(
                ide.language_status(main).semantic,
                SemanticStatus::Service {
                    state: ServiceState::Running,
                    ..
                }
            )
    });
    assert!(rename(&mut f, main).is_err());
}

/// P4H-010: a server that takes long to start holds nothing up. Typing,
/// undo and saving work before it answers, asking it something does not wait
/// for it, and it then gets the text as it is by now.
#[test]
fn editing_goes_on_while_a_server_starts() {
    let mut f = fixture(
        &["--semantic", "--delay", "initialize=3000"],
        ServerReadiness::Running,
    );
    let main = f.ide.open_file(&f.root.join("src/main.rs")).unwrap();
    let starting = |ide: &Ide| {
        matches!(
            ide.language_status(main).semantic,
            SemanticStatus::Service {
                state: ServiceState::Starting,
                ..
            }
        )
    };
    poll_until(&mut f.ide, "the server to start", |ide, _| starting(ide));
    caret_after(&mut f.ide, main, "helper();\n");
    type_text(&mut f.ide, main, "    // gone\n");
    f.ide.undo(main);
    type_text(&mut f.ide, main, "    // LINT typed early\n");
    f.ide.save(main).unwrap();
    poll_until(&mut f.ide, "the save", |ide, _| {
        !ide.document(main).unwrap().is_dirty()
    });
    // Asking for what only the server knows is refused or waits; it does
    // not hold the thread that asked.
    let _ = f.ide.request_completion(main, CompletionTrigger::Invoked);
    f.ide.poll(Instant::now());
    assert!(starting(&f.ide), "all of that before the server answered");
    let saved = fs::read_to_string(f.root.join("src/main.rs")).unwrap();
    assert!(saved.contains("typed early"), "{saved}");

    poll_until(
        &mut f.ide,
        "what the server says of the new text",
        |ide, _| {
            let doc = ide.document(main).unwrap();
            doc.diagnostics
                .iter()
                .any(|d| doc.text.slice_to_string(d.range.clone()).contains("LINT"))
        },
    );
}

/// P4H-010: the experiment under which servers load less ahead starts the
/// servers that have such a mode again, both ways; setting what is already
/// so restarts nothing.
#[test]
fn loading_less_ahead_restarts_the_server_and_can_be_taken_back() {
    use ide_core::settings_catalogue::SettingScope;
    let mut f = fixture(&["--semantic"], ServerReadiness::Running);
    let main = open(&mut f, "src/main.rs");
    let pid = |ide: &Ide| {
        let statuses = ide.service_statuses();
        assert_eq!(statuses.len(), 1);
        (statuses[0].state == ServiceState::Running)
            .then_some(statuses[0].pid)
            .flatten()
    };
    poll_until(&mut f.ide, "the server", |ide, _| pid(ide).is_some());
    let first = pid(&f.ide);
    let set = |ide: &mut Ide, on: bool| {
        ide.set_setting(
            "experiments.servers_load_less",
            &SettingScope::Application,
            serde_json::Value::Bool(on),
        )
        .unwrap();
    };
    // Its value now: nothing to do.
    set(&mut f.ide, false);
    f.ide.poll(Instant::now());
    assert_eq!(pid(&f.ide), first);
    set(&mut f.ide, true);
    poll_until(&mut f.ide, "the server with less ahead", |ide, _| {
        pid(ide).is_some_and(|p| Some(p) != first)
    });
    let second = pid(&f.ide);
    set(&mut f.ide, false);
    poll_until(&mut f.ide, "the server as before", |ide, _| {
        pid(ide).is_some_and(|p| Some(p) != second)
    });
    // Economy does the same; Full has nothing to add to this server.
    let mode = |ide: &mut Ide, mode: &str| {
        ide.set_setting(
            "language_servers.mode",
            &SettingScope::Application,
            serde_json::Value::from(mode),
        )
        .unwrap();
    };
    let third = pid(&f.ide);
    mode(&mut f.ide, "economy");
    poll_until(&mut f.ide, "the server of Economy", |ide, _| {
        pid(ide).is_some_and(|p| Some(p) != third)
    });
    let fourth = pid(&f.ide);
    mode(&mut f.ide, "full");
    poll_until(&mut f.ide, "the server of Full", |ide, _| {
        pid(ide).is_some_and(|p| Some(p) != fourth)
    });
    let fifth = pid(&f.ide);
    mode(&mut f.ide, "adaptive");
    f.ide.poll(Instant::now());
    assert_eq!(pid(&f.ide), fifth);
    assert!(matches!(
        f.ide.language_status(main).semantic,
        SemanticStatus::Service { .. }
    ));
}

/// P4-040: a question that finds no answer in time says that the server is
/// still reading the project and how to wait for it. Before, it said only
/// that the time ran out, which reads as a failure of the question.
#[test]
fn a_question_that_runs_out_of_time_while_the_server_loads_says_so() {
    use ide_contracts::{CapabilityDescriptor, ContractId, ExtensionId, Origin};
    use ide_core::access::{AccessClass, CallContext, Caller, CancelToken, Deadline, Sensitivity};
    use ide_core::ai::tools::{ToolErrorKind, ToolStart, validate};
    use ide_core::capabilities::{
        Capability, CapabilityHandler, CostHints, NativeCapability, budget,
    };
    let mut f = fixture(&["--semantic", "--loading", "status"], status());
    let main = open(&mut f, "src/main.rs");
    let lib = open(&mut f, "src/lib.rs");
    f.ide.set_workspace_sharing(true).unwrap();
    // A question no server answers.
    f.ide
        .register_capability(Capability {
            descriptor: CapabilityDescriptor {
                id: "acme.unanswered".into(),
                version: 1,
                contract: ContractId::parse("sorite.capability.query").unwrap(),
                description: "A question without an answer.".into(),
                output: "text.".into(),
                input_schema: serde_json::json!({
                    "type": "object",
                    "properties": {"path": {"type": "string"}},
                    "additionalProperties": false
                }),
                class: AccessClass::Query(Sensitivity::Structure),
                cost: CostHints {
                    may_block: true,
                    expected_bytes: 16,
                },
                limits: budget(1024, 1024, 10, Duration::from_millis(20)),
                origin: Origin::Extension {
                    id: ExtensionId::parse("acme.tool").unwrap(),
                },
                tool: false,
                context: None,
            },
            handler: CapabilityHandler::Native(NativeCapability::Query {
                owner: "tests",
                validate: validate::optional_path,
                start: |s, call, _, _, _| {
                    s.pend(call, |_, _| None);
                    Ok(ToolStart::Pending)
                },
            }),
        })
        .unwrap();
    let ask = |f: &mut Fixture| {
        let cx = CallContext::new(Caller::User, CancelToken::new(), Deadline::NONE);
        let ticket = f
            .ide
            .call_capability(
                &cx,
                "acme.unanswered",
                serde_json::json!({"path": "src/main.rs"}),
            )
            .unwrap();
        let end = Instant::now() + Duration::from_secs(10);
        loop {
            if let Some(answer) = f.ide.poll_capability(ticket) {
                return answer.unwrap_err();
            }
            assert!(Instant::now() < end, "the limit never passed");
            std::thread::sleep(Duration::from_millis(5));
        }
    };
    assert!(matches!(
        readiness(&f.ide, main),
        Some(Readiness::Loading(_))
    ));
    let why = ask(&mut f);
    assert_eq!(why.kind, ToolErrorKind::Limit);
    assert!(
        why.message.contains("still reading the project")
            && why.message.contains("sorite.open_for_analysis")
            && why.message.contains("`wait`"),
        "{why:?}"
    );
    mark(&mut f, lib, "FINISH_LOADING", true);
    let why = ask(&mut f);
    assert_eq!(why.message, "the call ran past its time limit");
}

/// P4H-010: with memory short, the server of files that have been hidden
/// for a while stops, keeps their unsaved text, and is back as soon as one
/// is shown.
#[test]
fn a_server_of_hidden_files_gives_way_to_short_memory_and_comes_back() {
    use ide_core::indexing::governor::MemoryPressure;
    let mut f = fixture(&[], ServerReadiness::Running);
    fs::write(f.root.join("notes.txt"), "notes\n").unwrap();
    let main = open(&mut f, "src/main.rs");
    f.ide.open_file(&f.root.join("notes.txt")).unwrap();
    type_text(&mut f.ide, main, "// unsaved\n");
    // Named as the core names it, like the window does: the temporary
    // folder can have a second name (a short one on Windows).
    let root = ide_core::workspace::canonicalize(&f.root).unwrap();
    let show = |f: &mut Fixture, name: &str| {
        let path = root.join(name);
        f.ide
            .set_indexing_focus(Some(&path), std::slice::from_ref(&path));
    };
    let running = |ide: &Ide| {
        matches!(
            ide.language_status(main).semantic,
            SemanticStatus::Service {
                state: ServiceState::Running,
                ..
            }
        )
    };
    let start = Instant::now();
    let after = |s: u64| start + Duration::from_secs(s);
    f.ide.pretend_memory_pressure(MemoryPressure::Critical);

    // On screen: it stays, however long.
    show(&mut f, "src/main.rs");
    f.ide.reclaim_at(after(10_000));
    assert!(running(&f.ide));

    // Hidden: it stays for five minutes, and while memory is only getting
    // short.
    show(&mut f, "notes.txt");
    f.ide.reclaim_at(after(20_000));
    f.ide.reclaim_at(after(20_299));
    f.ide.pretend_memory_pressure(MemoryPressure::Elevated);
    f.ide.reclaim_at(after(20_900));
    assert!(running(&f.ide));
    f.ide.pretend_memory_pressure(MemoryPressure::Critical);
    f.ide.reclaim_at(after(20_901));
    let events = poll_until(&mut f.ide, "the server to stop", |ide, _| !running(ide));
    let said = |events: &[IdeEvent]| {
        events.iter().any(
            |e| matches!(e, IdeEvent::Notice(n) if format!("{n:?}").contains("Memory is short")),
        )
    };
    if !said(&events) {
        poll_until(&mut f.ide, "the notice", |_, events| said(events));
    }
    // Nothing brings it back while the file is hidden.
    let until = Instant::now() + Duration::from_millis(200);
    while Instant::now() < until {
        f.ide.poll(Instant::now());
        std::thread::sleep(Duration::from_millis(5));
    }
    assert!(!running(&f.ide));
    assert!(
        f.ide
            .document(main)
            .unwrap()
            .text
            .text()
            .contains("// unsaved")
    );

    show(&mut f, "src/main.rs");
    poll_until(&mut f.ide, "the server to come back", |ide, _| running(ide));
}

/// P4E-072: in Economy a server whose files have been hidden for ten minutes
/// stops although memory is not short and on a system that cannot tell, and
/// is back when one is shown. In Adaptive, the default, it stays.
#[test]
fn economy_stops_the_server_of_files_hidden_for_ten_minutes() {
    use ide_core::indexing::governor::MemoryPressure;
    use ide_core::settings_catalogue::SettingScope;
    let mut f = fixture(&[], ServerReadiness::Running);
    fs::write(f.root.join("notes.txt"), "notes\n").unwrap();
    let main = open(&mut f, "src/main.rs");
    f.ide.open_file(&f.root.join("notes.txt")).unwrap();
    type_text(&mut f.ide, main, "// unsaved\n");
    let root = ide_core::workspace::canonicalize(&f.root).unwrap();
    let show = |ide: &mut Ide, name: &str| {
        let path = root.join(name);
        ide.set_indexing_focus(Some(&path), std::slice::from_ref(&path));
    };
    let pid = |ide: &Ide| {
        let statuses = ide.service_statuses();
        let first = statuses.first()?;
        (first.state == ServiceState::Running)
            .then_some(first.pid)
            .flatten()
    };
    let start = Instant::now();
    let after = |s: u64| start + Duration::from_secs(s);
    f.ide.pretend_memory_pressure(MemoryPressure::Normal);
    poll_until(&mut f.ide, "the server", |ide, _| pid(ide).is_some());
    let first = pid(&f.ide);

    // Adaptive: it stays, however long its file is hidden.
    show(&mut f.ide, "notes.txt");
    f.ide.reclaim_at(after(10_000));
    f.ide.reclaim_at(after(20_000));
    f.ide.poll(Instant::now());
    assert_eq!(pid(&f.ide), first);

    let mode = |ide: &mut Ide, mode: &str| {
        ide.set_setting(
            "language_servers.mode",
            &SettingScope::Application,
            serde_json::Value::from(mode),
        )
        .unwrap();
    };
    mode(&mut f.ide, "economy");
    // Started again once, with the lighter start that this server has.
    poll_until(&mut f.ide, "the server of Economy", |ide, _| {
        pid(ide).is_some_and(|p| Some(p) != first)
    });
    let first = pid(&f.ide);

    // On screen it stays; hidden it has ten minutes from then on.
    show(&mut f.ide, "src/main.rs");
    f.ide.reclaim_at(after(30_000));
    assert_eq!(pid(&f.ide), first);
    show(&mut f.ide, "notes.txt");
    f.ide.reclaim_at(after(40_000));
    f.ide.reclaim_at(after(40_599));
    assert_eq!(pid(&f.ide), first);
    f.ide.reclaim_at(after(40_600));
    let mut told = false;
    poll_until(&mut f.ide, "the server to stop", |ide, events| {
        told |= events
            .iter()
            .any(|e| matches!(e, IdeEvent::Notice(n) if format!("{n:?}").contains("Economy: ")));
        pid(ide).is_none() && told
    });
    let text = f.ide.document(main).unwrap().text.text();
    assert!(text.contains("// unsaved"));
    show(&mut f.ide, "src/main.rs");
    poll_until(&mut f.ide, "the server to come back", |ide, _| {
        pid(ide).is_some_and(|p| Some(p) != first)
    });
}

/// Measurement (P4H-010, contention): how long a real server takes to be
/// ready, to report an error typed into the open file and to complete a name
/// while other programs keep the processors busy, and the longest time that
/// Sorite's own thread was held meanwhile. `SORITE_INDEX_CORPUS` and
/// `SORITE_INDEX_FILE` as below; `SORITE_LOAD` names the program to run
/// beside it and its arguments (JSON list, `{n}` is the copy's number),
/// started again whenever it ends; `SORITE_LOAD_COPIES` how many at once.
#[test]
#[ignore = "requires a language server and a corpus entry"]
fn measure_a_server_that_starts_beside_builds() {
    use std::sync::Arc;
    use std::sync::atomic::{AtomicBool, Ordering};
    let corpus = std::env::var_os("SORITE_INDEX_CORPUS").expect("SORITE_INDEX_CORPUS");
    let file = std::env::var("SORITE_INDEX_FILE").expect("SORITE_INDEX_FILE");
    let load: Vec<String> =
        serde_json::from_str(&std::env::var("SORITE_LOAD").expect("SORITE_LOAD")).unwrap();
    let copies: Vec<usize> = std::env::var("SORITE_LOAD_COPIES")
        .unwrap_or_else(|_| "0,1,4".into())
        .split(',')
        .map(|n| n.parse().unwrap())
        .collect();
    let root = ide_core::workspace::canonicalize(std::path::Path::new(&corpus)).unwrap();
    for copies in copies {
        let stop = Arc::new(AtomicBool::new(false));
        let builds: Vec<_> = (0..copies)
            .map(|n| {
                let (stop, load) = (stop.clone(), load.clone());
                std::thread::spawn(move || {
                    let args = load[1..].iter().map(|a| a.replace("{n}", &n.to_string()));
                    let args: Vec<String> = args.collect();
                    let mut ran = 0;
                    while !stop.load(Ordering::SeqCst) {
                        let mut build = Command::new(&load[0])
                            .args(&args)
                            .stdout(std::process::Stdio::null())
                            .stderr(std::process::Stdio::null())
                            .spawn()
                            .unwrap();
                        ran += 1;
                        while build.try_wait().unwrap().is_none() {
                            if stop.load(Ordering::SeqCst) {
                                let _ = build.kill();
                            }
                            std::thread::sleep(Duration::from_millis(20));
                        }
                    }
                    ran
                })
            })
            .collect();
        std::thread::sleep(Duration::from_secs(if copies > 0 { 2 } else { 0 }));
        let dir = tempfile::tempdir().unwrap();
        let mut ide = Ide::new(IdeOptions::new(ConfigPaths::at(dir.path())));
        let began = Instant::now();
        ide.open_workspace(&root).unwrap();
        ide.set_workspace_trust(true).unwrap();
        let doc = ide.open_file(&root.join(&file)).unwrap();
        let mut held = Duration::ZERO;
        let mut wait = |ide: &mut Ide, what: &str, done: &mut dyn FnMut(&mut Ide) -> bool| {
            loop {
                assert!(began.elapsed() < Duration::from_secs(600), "{what}");
                let at = Instant::now();
                ide.poll(at);
                held = held.max(at.elapsed());
                if done(ide) {
                    return began.elapsed();
                }
                ide.wait_for_background(Duration::from_millis(5));
            }
        };
        let ready = wait(&mut ide, "ready", &mut |ide| {
            ide.document_readiness(doc)
                .is_some_and(|s| s.state.is_ready())
        });
        let before = ide.document(doc).unwrap().diagnostics.len();
        let end = ide.document(doc).unwrap().text.len_chars();
        ide.set_selection(doc, Selection::caret(end));
        type_text(&mut ide, doc, "\nfn sorite_probe() -> i32 { \"\" }\n");
        let asked = began.elapsed();
        let error = wait(&mut ide, "an error", &mut |ide| {
            ide.document(doc).unwrap().diagnostics.len() > before
        });
        type_text(&mut ide, doc, "fn sorite_other() { sorite_pro");
        ide.request_completion(doc, CompletionTrigger::Invoked)
            .unwrap();
        let again = began.elapsed();
        let completed = wait(&mut ide, "a completion", &mut |ide| {
            ide.completion().is_some_and(|v| {
                v.entries
                    .iter()
                    .any(|e| e.label.starts_with("sorite_probe"))
            })
        });
        stop.store(true, Ordering::SeqCst);
        let ran: usize = builds.into_iter().map(|b| b.join().unwrap()).sum();
        println!(
            "beside {copies} builds ({ran} started): ready {ready:.1?}, error {:.1?}, completion {:.1?}, longest hold {held:.1?}",
            error.saturating_sub(asked),
            completed.saturating_sub(again),
        );
        ide.shutdown();
    }
}

/// Measurement (P4H-009): how long a real server takes to load a project
/// while Sorite builds its indexes from nothing, and how long they take.
/// Set `SORITE_INDEX_CORPUS` to the folder and `SORITE_INDEX_FILE` to the
/// file in it that is opened.
#[test]
#[ignore = "requires a language server and a corpus entry"]
fn measure_a_server_that_starts_while_the_index_is_built() {
    let corpus = std::env::var_os("SORITE_INDEX_CORPUS").expect("SORITE_INDEX_CORPUS");
    let file = std::env::var("SORITE_INDEX_FILE").expect("SORITE_INDEX_FILE");
    let root = ide_core::workspace::canonicalize(std::path::Path::new(&corpus)).unwrap();
    for indexed in [false, true, false, true, false, true] {
        let dir = tempfile::tempdir().unwrap();
        let mut ide = Ide::new(IdeOptions::new(ConfigPaths::at(dir.path())));
        ide.set_symbol_index(indexed).unwrap();
        ide.set_text_index(indexed).unwrap();
        let began = Instant::now();
        ide.open_workspace(&root).unwrap();
        ide.set_workspace_trust(true).unwrap();
        let doc = ide.open_file(&root.join(&file)).unwrap();
        let (mut ready, mut index) = (None, None);
        while ready.is_none() || (indexed && index.is_none()) {
            assert!(began.elapsed() < Duration::from_secs(300));
            ide.poll(Instant::now());
            ide.wait_for_background(Duration::from_millis(5));
            let state = ide.document_readiness(doc);
            if ready.is_none() && state.is_some_and(|s| s.state.is_ready()) {
                ready = Some(began.elapsed());
            }
            let some = ide.indexing_status().is_some_and(|s| s.indexed > 100);
            if index.is_none() && some && ide.indexing_idle() {
                index = Some(began.elapsed());
            }
        }
        println!("indexed {indexed}: server ready {ready:?}, index built {index:?}");
        ide.shutdown();
    }
}
