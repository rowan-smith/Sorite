//! What an extension with code of its own gets from the core (EM-016B):
//! nothing that its permissions do not allow, and nothing after it was
//! turned off. The extension here is an ordinary program that asks for
//! whatever the test says; what keeps a real one in its process is tested
//! in `apps/extension-host`.

use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use ide_core::access::CancelToken;
use ide_core::config::ConfigPaths;
use ide_core::contracts::wire::CallerRecord;
use ide_core::documents::DocumentId;
use ide_core::extension_diagnostics::ExtensionCode;
use ide_core::extension_disable::{DisableChoice, DisableOutcome, OperationKind};
use ide_core::extension_modules::{Answer, Limits, ModuleCall};
use ide_core::extensions::history::EventKind;
use ide_core::extensions::{ExtensionSource, ExtensionState, package};
use ide_core::resource_monitor::ResourceKind;
use ide_core::transaction::ProposalSource;
use ide_core::{Ide, IdeOptions};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};

const ID: &str = "example.with-code";
const ALL: &[&str] = &["workspace.read", "workspace.structure", "workspace.propose"];

fn stand_in() -> PathBuf {
    let exe = std::env::current_exe().unwrap();
    let dir = exe.parent().unwrap().parent().unwrap();
    let path = dir.join(format!(
        "ide-fake-extension{}",
        std::env::consts::EXE_SUFFIX
    ));
    if !path.exists() {
        let status = std::process::Command::new(env!("CARGO"))
            .args(["build", "-p", "ide-extension-worker", "--bins"])
            .status()
            .unwrap();
        assert!(status.success());
    }
    path
}

struct Fixture {
    dir: tempfile::TempDir,
    root: PathBuf,
    ide: Ide,
}

/// The extension installed and turned on with `permissions`, in a folder
/// that may run code and may be shared.
fn fixture(permissions: &[&str]) -> Fixture {
    let dir = tempfile::tempdir().unwrap();
    let base = ide_core::workspace::canonicalize(dir.path()).unwrap();
    let root = base.join("work");
    std::fs::create_dir_all(root.join("src")).unwrap();
    std::fs::write(root.join("src/a.rs"), "fn one() {}\nfn two() {}\n").unwrap();
    std::fs::write(base.join("outside.txt"), "not yours").unwrap();
    std::fs::write(root.join(".env"), "TOKEN=not-yours\n").unwrap();
    let mut ide = Ide::new(IdeOptions::new(ConfigPaths::at(base.join("config"))));
    ide.open_workspace(&root).unwrap();
    ide.set_workspace_trust(true).unwrap();
    ide.set_workspace_sharing(true).unwrap();
    let mut f = Fixture { dir, root, ide };
    f.ide.set_extension_program(stand_in(), Limits::default());
    f.install(permissions);
    f
}

impl Fixture {
    fn install(&mut self, permissions: &[&str]) {
        self.install_code("code", permissions, "");
    }

    fn install_code(&mut self, code: &str, permissions: &[&str], limits: &str) {
        let folder = self.dir.path().join("package");
        std::fs::create_dir_all(&folder).unwrap();
        let asked: String = permissions
            .iter()
            .map(|p| format!("\n[[permissions]]\nname = \"{p}\"\nreason = \"A test.\"\n"))
            .collect();
        std::fs::write(
            folder.join("extension.toml"),
            format!(
                r#"manifest_version = 7
id = "{ID}"
name = "With Code"
version = "1.0.0"
publisher = "example"
description = "A test."
license = "MIT"

[host]
api = "^0.1"

[code]
kind = "module"
file = "module"
sha256 = "{:x}"
{limits}
{asked}
{}"#,
                Sha256::digest(code),
                ["echo", "ask", "fails", "wait"]
                    .map(|name| format!(
                        "[[contributes.commands]]\nid = \"{name}\"\ntitle = \"Call {name}\"\naction = {{ call = \"{name}\" }}\n"
                    ))
                    .concat(),
            ),
        )
        .unwrap();
        std::fs::write(folder.join("module"), code).unwrap();
        let out = tempfile::tempdir_in(self.dir.path()).unwrap();
        let (path, _) = package::build(&folder, out.path()).unwrap();
        self.ide.check_extension_package(&path).unwrap();
        self.settle();
        self.ide
            .install_extension_package(DisableChoice {
                disable_dependents: true,
                stop_operations: true,
            })
            .unwrap();
        self.settle();
        self.ide.dismiss_extension_package();
        if !permissions.is_empty() {
            self.ide.grant_extension(ID, true).unwrap();
        }
    }

    fn settle(&mut self) {
        self.until("the package", |ide| !ide.extension_package().is_busy());
    }

    fn until(&mut self, what: &str, mut done: impl FnMut(&mut Ide) -> bool) {
        let deadline = Instant::now() + Duration::from_secs(20);
        while !done(&mut self.ide) {
            assert!(Instant::now() < deadline, "{what}");
            self.ide.poll(Instant::now());
            self.ide.wait_for_background(Duration::from_millis(5));
        }
    }

    fn start(&mut self, name: &str, input: Value) -> Result<ModuleCall, String> {
        self.ide
            .call_extension(ID, name, input, None, &CancelToken::new())
    }

    fn end(&mut self, call: ModuleCall) -> Result<Answer, String> {
        let mut answer = None;
        self.until("an answer", |ide| {
            answer = ide.take_extension_answer(call);
            answer.is_some()
        });
        answer.unwrap().map_err(|e| e.to_string())
    }

    /// Let the extension ask for `ask`.
    fn ask(&mut self, ask: Value) -> Result<String, String> {
        let call = self.start("ask", ask).unwrap();
        self.end(call).map(|answer| match answer {
            Answer::Text { text } => text,
            other => panic!("{other:?}"),
        })
    }

    fn read(&mut self, path: &str) -> Result<String, String> {
        self.ask(json!({"what": "read", "path": path}))
    }

    fn code(&self) -> ExtensionCode {
        self.ide.extension_diagnostics(ID).unwrap().code.unwrap()
    }

    /// What its channel in Output got from the command `name`.
    fn command(&mut self, name: &str, active: Option<DocumentId>) -> Vec<String> {
        let channel = format!("extension/{ID}");
        let lines = |ide: &Ide, after| ide.output_since(&channel, after, 100).map(|p| p.lines);
        let before = lines(&self.ide, 0).and_then(|l| l.last().map(|l| l.seq));
        let before = before.unwrap_or(0);
        let id = format!("{ID}/{name}");
        self.ide.execute_command(&id, active).unwrap();
        let mut said = Vec::new();
        self.until("its words", |ide| {
            said = lines(ide, before).unwrap_or_default();
            !said.is_empty()
        });
        said.into_iter().map(|l| l.text).collect()
    }

    fn gone(&mut self) {
        self.until("its process ends", |ide| ide.extension_processes() == 0);
    }
}

#[test]
fn it_gets_what_its_permissions_allow() {
    let mut f = fixture(ALL);
    assert_eq!(f.ide.extension_processes(), 0, "nothing before a call");
    let text = f.read("src/a.rs").unwrap();
    assert!(text.contains("2: fn two() {}"), "{text}");
    assert_eq!(f.ide.extension_processes(), 1);
    let some = f
        .ask(json!({"what": "read", "path": "src/a.rs", "start_line": 2, "end_line": 2}))
        .unwrap();
    assert!(
        some.contains("fn two") && !some.contains("fn one"),
        "{some}"
    );
    let files = f.ask(json!({"what": "files"})).unwrap();
    assert!(files.contains("src/a.rs"), "{files}");
    f.ask(json!({"what": "projects"})).unwrap();
    // An open document is read as it is in the editor.
    let doc = f.ide.open_file(&f.root.join("src/a.rs")).unwrap();
    f.until("the document", |ide| ide.document(doc).is_some());
    f.ide
        .edit(doc, ide_core::text::EditCommand::Insert("// new\n".into()));
    let text = f.read("src/a.rs").unwrap();
    assert!(text.contains("1: // new"), "{text}");
    let call = f.start("note", Value::Null).unwrap();
    assert_eq!(f.end(call), Ok(Answer::Nothing));
    let (status, record) = f.ide.extension_module_status(ID).unwrap();
    assert_eq!(status.starts, 1);
    assert_eq!(record.len(), 1);
    assert_eq!(record[0].text, "a line");
}

/// A program that says that the system does not hold it runs nothing.
#[test]
fn nothing_runs_where_the_system_does_not_hold_it() {
    let mut f = fixture(ALL);
    f.install_code("not held", ALL, "");
    let why = f.read("src/a.rs").unwrap_err();
    assert!(why.contains("cannot run on this system"), "{why}");
    f.gone();
}

/// A proposal is asked about before it is read, and counts like any call.
#[test]
fn proposals_are_checked_first_and_counted() {
    let wrong = json!({"what": "propose", "plan": {"no": "plan"}});
    let mut f = fixture(&["workspace.structure"]);
    let why = f.ask(wrong.clone()).unwrap_err();
    assert!(why.contains("no grant"), "{why}");
    let mut f = fixture(ALL);
    let answers: Vec<String> = (0..130)
        .map(|_| f.ask(wrong.clone()).unwrap_err())
        .collect();
    assert!(!answers[0].contains("a minute"), "{}", answers[0]);
    assert!(answers[129].contains("a minute"), "{}", answers[129]);
}

#[test]
fn it_gets_nothing_its_permissions_do_not_allow() {
    let everything = [
        json!({"what": "read", "path": "src/a.rs"}),
        json!({"what": "files"}),
        json!({"what": "projects"}),
        json!({"what": "outline", "path": "src/a.rs"}),
        json!({"what": "symbols", "query": "one"}),
        json!({"what": "propose", "plan": plan("a.txt")}),
    ];
    let mut f = fixture(&["workspace.structure"]);
    let refused: Vec<bool> = everything
        .iter()
        .map(|ask| f.ask(ask.clone()).is_err_and(|e| e.contains("no grant")))
        .collect();
    assert_eq!(refused, [true, false, false, false, false, true]);
    assert!(f.ide.pending_proposals().is_empty());

    let mut f = fixture(&["workspace.read"]);
    f.read("src/a.rs").unwrap();
    for ask in &everything[1..] {
        let why = f.ask(ask.clone()).unwrap_err();
        assert!(why.contains("no grant"), "{ask}: {why}");
    }
}

#[test]
fn it_reads_only_what_may_leave_the_folder() {
    let mut f = fixture(ALL);
    let outside = f.dir.path().join("outside.txt");
    #[cfg(unix)]
    std::os::unix::fs::symlink(&outside, f.root.join("link.txt")).unwrap();
    for path in [
        "../outside.txt",
        &outside.display().to_string(),
        "src/../../outside.txt",
        "link.txt",
        ".env",
        "missing.txt",
        "src",
        "",
    ] {
        let why = f.read(path).unwrap_err();
        assert!(!why.contains("not yours"), "{path}: {why}");
    }
}

fn plan(path: &str) -> Value {
    json!({"explanation": "A new file.", "new_files": [{"path": path, "text": "new\n"}]})
}

#[test]
fn what_it_changes_waits_for_the_person() {
    let mut f = fixture(ALL);
    let told = f
        .ask(json!({"what": "propose", "plan": plan("b.txt")}))
        .unwrap();
    assert!(told.contains("wait"), "{told}");
    let pending = f.ide.pending_proposals();
    assert_eq!(pending.len(), 1);
    match &pending[0].proposal.source {
        ProposalSource::Caller(CallerRecord::Extension { id }) => assert_eq!(id.as_str(), ID),
        other => panic!("{other:?}"),
    }
    assert!(!f.root.join("b.txt").exists());

    // A change of a file it did not read, or of an older one, is refused.
    let change = json!({"explanation": "x", "changes": [{
        "path": "src/a.rs", "revision": "1",
        "edits": [{"start_line": 1, "end_line": 1, "old_text": "fn one() {}\n", "new_text": "fn 1() {}\n"}],
    }]});
    f.ask(json!({"what": "propose", "plan": change}))
        .unwrap_err();
    for bad in [
        json!({"what": "propose", "plan": plan("../b.txt")}),
        json!({"what": "propose", "plan": plan(".git/hooks/pre-commit")}),
        json!({"what": "propose", "plan": {"explanation": "x", "command": "x"}}),
    ] {
        f.ask(bad.clone()).unwrap_err();
    }
    assert_eq!(f.ide.pending_proposals().len(), 1);
}

#[test]
fn losing_a_permission_ends_it() {
    type Change = fn(&mut Ide);
    let changes: [(&str, Change); 4] = [
        ("turned off", |ide| {
            ide.disable_extension(
                ID,
                DisableChoice {
                    disable_dependents: true,
                    stop_operations: true,
                },
            )
            .map(|_| ())
            .unwrap();
        }),
        ("permissions withdrawn", |ide| {
            ide.revoke_extension(ID).unwrap()
        }),
        ("folder not trusted", |ide| {
            ide.set_workspace_trust(false).unwrap();
        }),
        ("folder not shared", |ide| {
            ide.set_workspace_sharing(false).unwrap();
        }),
    ];
    for (what, change) in changes {
        let mut f = fixture(ALL);
        f.read("src/a.rs").unwrap();
        let call = f.start("wait", Value::Null).unwrap();
        change(&mut f.ide);
        let asked = Instant::now();
        let why = f.end(call).unwrap_err();
        assert!(why.contains("was ended"), "{what}: {why}");
        f.gone();
        assert!(asked.elapsed() < Duration::from_secs(4), "{what}");
        // What it is asked next depends on what is left.
        match f.start("echo", Value::Null) {
            Err(_) => assert_ne!(what, "folder not shared"),
            Ok(_) => {
                assert_eq!(what, "folder not shared");
                f.read("src/a.rs").unwrap_err();
            }
        }
    }
}

#[test]
fn an_answer_about_a_document_that_changed_is_dropped() {
    let mut f = fixture(ALL);
    let doc = f.ide.open_file(&f.root.join("src/a.rs")).unwrap();
    f.until("the document", |ide| ide.document(doc).is_some());
    for changed in [false, true] {
        let call = f
            .ide
            .call_extension(ID, "echo", json!("x"), Some(doc), &CancelToken::new())
            .unwrap();
        if changed {
            f.ide
                .edit(doc, ide_core::text::EditCommand::Insert("x".into()));
        }
        let answer = f.end(call);
        assert_eq!(answer.is_err(), changed, "{answer:?}");
    }
}

#[test]
fn without_a_program_or_code_there_is_nothing() {
    let mut f = fixture(ALL);
    assert!(
        f.ide
            .call_extension("nobody.at-all", "x", Value::Null, None, &CancelToken::new())
            .is_err()
    );
    let mut plain = Ide::new(IdeOptions::new(ConfigPaths::at(f.dir.path().join("other"))));
    plain.open_workspace(Path::new(&f.root)).unwrap();
    assert!(
        plain
            .call_extension(ID, "x", Value::Null, None, &CancelToken::new())
            .is_err()
    );
    // Another file in its place does not start.
    let record = f.ide.extensions().get(ID).unwrap();
    let ExtensionSource::User(folder) = &record.source else {
        panic!("{:?}", record.source);
    };
    std::fs::write(folder.join("module"), "other code").unwrap();
    let call = f.start("echo", Value::Null).unwrap();
    let why = f.end(call).unwrap_err();
    assert!(why.contains("changed since it was installed"), "{why}");
    assert_eq!(f.ide.extension_processes(), 0);
}

/// EM-017: a disabled extension holds no memory in the runtime. It is
/// shown as stopping until its process is gone.
#[test]
fn turned_off_it_is_gone() {
    let mut f = fixture(ALL);
    let call = f.start("wait", Value::Null).unwrap();
    f.until("its process", |ide| ide.extension_processes() == 1);
    let plan = f.ide.extension_disable_plan(ID).unwrap();
    assert_eq!(plan.operations.len(), 1, "{plan:?}");
    assert_eq!(plan.operations[0].kind, OperationKind::Code);
    assert_eq!(plan.operations[0].title, "wait");
    let choice = DisableChoice {
        disable_dependents: false,
        stop_operations: true,
    };
    match f.ide.disable_extension(ID, choice).unwrap() {
        DisableOutcome::Stopping(what) => {
            assert!(what.contains("its code"), "{what}");
            let on = f.ide.set_extension_enabled(ID, true);
            assert!(on.is_err(), "while it stops");
        }
        // It ended while the settings were written.
        DisableOutcome::Disabled => assert_eq!(f.ide.extension_processes(), 0),
        other => panic!("{other:?}"),
    }
    f.end(call).unwrap_err();
    f.until("the end of it", |ide| {
        ide.extensions().get(ID).unwrap().teardown.is_none()
    });
    assert_eq!(f.ide.extension_processes(), 0);
    // On again, it starts with a call and not before.
    f.ide.set_extension_enabled(ID, true).unwrap();
    let code = |ide: &Ide| ide.extension_diagnostics(ID).unwrap().code.unwrap();
    assert_eq!(code(&f.ide), ExtensionCode::default());
    f.read("src/a.rs").unwrap();
    assert!(code(&f.ide).running);
    // Removed, nothing of it stays either.
    f.ide.remove_extension(ID, choice).unwrap();
    f.until("its removal", |ide| ide.extensions().get(ID).is_none());
    f.gone();
}

/// Its process, calls and failures are its own in the manager, and its
/// words are never taken for Sorite's.
#[test]
fn the_manager_shows_what_it_does() {
    let mut f = fixture(ALL);
    f.read("src/a.rs").unwrap();
    let d = f.ide.extension_diagnostics(ID).unwrap();
    assert_eq!(d.processes_running, 1);
    assert_eq!(d.processes[0].kind, ResourceKind::Extension);
    assert_eq!(d.processes[0].label, "With Code");
    assert!(d.processes[0].shared_with.is_empty());
    let code = d.code.unwrap();
    assert_eq!((code.running, code.starts, code.calls), (true, 1, 1));
    let call = f.start("no such", Value::Null).unwrap();
    f.end(call).unwrap_err();
    let d = f.ide.extension_diagnostics(ID).unwrap();
    let last = &d.history[0];
    assert_eq!(last.kind, EventKind::Error);
    assert_eq!(
        last.reason,
        "its code: the extension answered with an error"
    );
}

/// Failing again and again it stays off, and says so, until the person
/// turns it off and on.
#[test]
fn what_cannot_start_stays_off() {
    let mut f = fixture(ALL);
    f.install_code("not held", ALL, "");
    let mut why = String::new();
    for _ in 0..12 {
        why = f.read("src/a.rs").unwrap_err();
        if f.code().stays_off.is_some() {
            break;
        }
    }
    let code = f.code();
    let off = code.stays_off.expect(&why);
    assert!(off.contains("cannot run on this system"), "{off}");
    assert!(!code.running);
    assert!(code.record.iter().any(|(sorite, _)| *sorite));
    f.ide
        .disable_extension(ID, DisableChoice::default())
        .unwrap();
    f.until("the end of it", |ide| {
        ide.extensions().get(ID).unwrap().teardown.is_none()
    });
    f.ide.set_extension_enabled(ID, true).unwrap();
    assert_eq!(f.code().stays_off, None);
}

#[test]
fn a_command_calls_its_code_and_shows_its_words() {
    let mut f = fixture(ALL);
    let doc = f.ide.open_file(&f.root.join("src/a.rs")).unwrap();
    f.until("the document", |ide| ide.document(doc).is_some());
    let secret = f.ide.open_file(&f.root.join(".env")).unwrap();
    f.until("the document", |ide| ide.document(secret).is_some());
    for (active, told) in [
        (Some(doc), r#"{"line":1,"path":"src/a.rs"}"#),
        // The name of a file that may not leave is not told either.
        (Some(secret), "null"),
        (None, "null"),
    ] {
        assert_eq!(
            f.command("echo", active),
            ["Sorite: the extension says:", told]
        );
    }
    let said = f.command("fails", None);
    assert_eq!(said[0], "Sorite: the extension says:");
    assert!(said[1].contains("no such call"), "{said:?}");
    f.until("the notice", |ide| {
        let notices = ide.output_since("notices", 0, 100).unwrap();
        notices
            .lines
            .last()
            .is_some_and(|l| l.text == "With Code: the extension answered with an error")
    });

    // Without the permission it is told no place.
    let mut f = fixture(&[]);
    let doc = f.ide.open_file(&f.root.join("src/a.rs")).unwrap();
    f.until("the document", |ide| ide.document(doc).is_some());
    assert_eq!(f.command("echo", Some(doc))[1], "null");
}

/// A manifest lowers the limits and never raises them.
#[test]
fn its_manifest_can_only_ask_for_less() {
    let mut f = fixture(ALL);
    f.install_code("code", ALL, "[limits]\ncall_timeout_ms = 300\n");
    let asked = Instant::now();
    let call = f.start("wait", Value::Null).unwrap();
    let why = f.end(call).unwrap_err();
    assert!(why.contains("took too long"), "{why}");
    assert!(
        asked.elapsed() < Duration::from_secs(4),
        "{:?}",
        asked.elapsed()
    );
    f.install_code("code", ALL, "[limits]\nmemory_mib = 512\n");
    f.read("src/a.rs").unwrap();
}

#[test]
fn where_no_code_runs_it_is_incompatible() {
    let mut f = fixture(ALL);
    let config = f.dir.path().join("config");
    let config = ide_core::workspace::canonicalize(&config).unwrap();
    f.ide.shutdown();
    let mut plain = Ide::new(IdeOptions::new(ConfigPaths::at(config)));
    plain.open_workspace(&f.root).unwrap();
    let record = plain.extensions().get(ID).unwrap();
    assert!(
        matches!(&record.state, ExtensionState::Incompatible(why) if why.contains("code")),
        "{:?}",
        record.state
    );
    let echo = format!("{ID}/echo");
    plain.execute_command(&echo, None).unwrap_err();
    plain.set_extension_program(stand_in(), Limits::default());
    assert!(plain.extensions().get(ID).unwrap().is_enabled());
}
