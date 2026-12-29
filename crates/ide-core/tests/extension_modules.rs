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
use ide_core::extension_disable::DisableChoice;
use ide_core::extension_modules::{Answer, Limits, ModuleCall};
use ide_core::extensions::package;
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
    f.install(permissions);
    let module = base.join("module");
    std::fs::write(&module, "code").unwrap();
    f.ide.set_extension_program(stand_in(), Limits::default());
    f.ide
        .set_extension_module(ID, module, Sha256::digest("code").into());
    f
}

impl Fixture {
    fn install(&mut self, permissions: &[&str]) {
        let folder = self.dir.path().join("package");
        std::fs::create_dir_all(&folder).unwrap();
        let asked: String = permissions
            .iter()
            .map(|p| format!("\n[[permissions]]\nname = \"{p}\"\nreason = \"A test.\"\n"))
            .collect();
        std::fs::write(
            folder.join("extension.toml"),
            format!(
                "manifest_version = 6\nid = \"{ID}\"\nname = \"With Code\"\nversion = \"1.0.0\"\npublisher = \"example\"\ndescription = \"A test.\"\nlicense = \"MIT\"\n\n[host]\napi = \"^0.1\"\n{asked}\n[[contributes.commands]]\nid = \"x\"\ntitle = \"X\"\naction = {{ insert_text = \"x\" }}\n"
            ),
        )
        .unwrap();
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
    let module = f.dir.path().join("module");
    std::fs::write(&module, "not held").unwrap();
    let digest = Sha256::digest("not held").into();
    f.ide.set_extension_module(ID, module, digest);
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
    std::fs::write(f.dir.path().join("module"), "other code").unwrap();
    let call = f.start("echo", Value::Null).unwrap();
    let why = f.end(call).unwrap_err();
    assert!(why.contains("changed since it was installed"), "{why}");
    assert_eq!(f.ide.extension_processes(), 0);
}
