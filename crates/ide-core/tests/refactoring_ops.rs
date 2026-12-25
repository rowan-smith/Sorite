//! Refactoring operations by provider capability (P4-014) against the
//! deterministic fake server: availability and disabled-state reasons
//! from a provider's table, operations proposed through code actions,
//! allowlisted server commands whose edits come back for review (and the
//! ones that are not run), file moves with reference updates, Unicode
//! identifiers, stale answers, and unsupported operations never asked of
//! the server.

use std::fs;
use std::path::PathBuf;
use std::process::Command;
use std::sync::Arc;
use std::time::{Duration, Instant};

use ide_core::config::ConfigPaths;
use ide_core::documents::DocumentId;
use ide_core::languages::CapabilitySet;
use ide_core::languages::LanguageId;
use ide_core::languages::lsp::{ServerConfig, ServiceState};
use ide_core::languages::provider::{
    LanguageProvider, ProviderError, ProviderId, ProviderRole, SemanticConfig,
};
use ide_core::languages::refactoring::{
    ActionGroups, InnerAction, Mechanism, RefactorCommand, RefactorEntry as E, RefactorOp as O,
    Support as S,
};
use ide_core::text::{EditCommand, Selection};
use ide_core::transaction::{ChangeKind, EditProposal};
use ide_core::{Ide, IdeEvent, IdeOptions, SemanticStatus};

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

fn config(args: &[String]) -> ServerConfig {
    ServerConfig {
        id: "fake".into(),
        command: fake_server(),
        args: args.to_vec(),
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
        // `--loading status` simulates a server that reports indexing the
        // way rust-analyzer does; otherwise the fake answers completely.
        readiness: if args.iter().any(|a| a == "--loading") {
            ide_core::languages::lsp::ServerReadiness::Status {
                method: "experimental/serverStatus".into(),
                pointer: "/quiescent".into(),
                ready: vec![serde_json::Value::Bool(true)],
                busy: vec![serde_json::Value::Bool(false)],
                capability: None,
            }
        } else {
            ide_core::languages::lsp::ServerReadiness::Running
        },
    }
}

const fn action(kinds: &'static [&'static str], titles: &'static [&'static str]) -> Mechanism {
    Mechanism::CodeAction { kinds, titles }
}

const TABLE: &[E] = &[
    E::new(O::RenameSymbol, Mechanism::Rename, S::Verified, ""),
    E::new(O::MoveFile, Mechanism::FileRename, S::Verified, ""),
    E::new(
        O::ExtractVariable,
        action(&["refactor.extract"], &["extract into variable"]),
        S::Verified,
        "",
    ),
    E::new(
        O::ExtractFunction,
        action(&["refactor.extract"], &["extract into function"]),
        S::Verified,
        "",
    ),
    E::new(
        O::ExtractType,
        action(&["refactor.extract"], &["extract into class"]),
        S::Partial,
        "",
    ),
    E::new(
        O::Inline,
        action(&["refactor.inline"], &[]),
        S::Verified,
        "",
    ),
    E::new(
        O::Convert,
        action(&["refactor.rewrite"], &["convert number"]),
        S::Verified,
        "",
    ),
    E::new(
        O::ExtractConstant,
        action(&["refactor.rewrite"], &["convert oddly"]),
        S::Verified,
        "",
    ),
    E::unsupported(O::SafeDelete, "the fake server cannot"),
];

/// Names the fake server's refactorings; no role, so languages never
/// resolve it for anything else.
#[derive(Debug)]
struct Refactors {
    id: ProviderId,
    args: Vec<String>,
    commands: &'static [RefactorCommand],
}

impl LanguageProvider for Refactors {
    fn id(&self) -> &ProviderId {
        &self.id
    }
    fn roles(&self) -> &[ProviderRole] {
        &[]
    }
    fn semantic(&self) -> Result<SemanticConfig, ProviderError> {
        Ok(SemanticConfig {
            server: config(&self.args),
            capabilities: CapabilitySet::empty(),
        })
    }
    fn refactorings(&self) -> &[E] {
        TABLE
    }
    fn refactor_commands(&self) -> &[RefactorCommand] {
        self.commands
    }
    fn action_groups(&self) -> Option<&'static ActionGroups> {
        Some(&GROUPS)
    }
}

/// The fake's `fake.menu`: its argument is the list of actions, and one
/// more fixes all of them.
const GROUPS: ActionGroups = ActionGroups {
    commands: &["fake.menu"],
    open: |_, arguments| {
        let inside = arguments[0].as_array().ok_or("it holds no list")?;
        let mut out: Vec<InnerAction> = inside
            .iter()
            .map(|a| InnerAction {
                title: a["title"].as_str().unwrap_or_default().to_owned(),
                action: a.clone(),
                fix_all: false,
            })
            .collect();
        let mut all = inside[0].clone();
        all["scope"] = "Document".into();
        out.push(InnerAction {
            title: "In this file".into(),
            action: all,
            fix_all: true,
        });
        Ok(out)
    },
};

const ALLOWED: &[RefactorCommand] = &[RefactorCommand {
    command: "fake.refactor",
    server_name: "ide-fake-lsp",
    min_version: Some("1.0"),
}];
const TOO_NEW: &[RefactorCommand] = &[RefactorCommand {
    command: "fake.refactor",
    server_name: "ide-fake-lsp",
    min_version: Some("2.0"),
}];

struct Fixture {
    _dir: tempfile::TempDir,
    root: PathBuf,
    record: PathBuf,
    ide: Ide,
}

fn fixture(
    extra: &[&str],
    commands: &'static [RefactorCommand],
    files: &[(&str, &str)],
) -> Fixture {
    let dir = tempfile::tempdir().unwrap();
    fs::create_dir_all(dir.path().join("config")).unwrap();
    // The open folder is canonical (`/private/var` on macOS), so the
    // paths the test names must be too.
    let root = ide_core::workspace::canonicalize(dir.path())
        .unwrap()
        .join("project");
    fs::create_dir_all(root.join("src")).unwrap();
    for (name, text) in files {
        fs::write(root.join(name), text).unwrap();
    }
    let record = dir.path().join("record.jsonl");
    let mut args: Vec<String> = vec!["--semantic".into(), "--record".into()];
    args.push(record.display().to_string());
    args.extend(extra.iter().map(|a| (*a).to_owned()));
    let mut options = IdeOptions::new(ConfigPaths::at(dir.path().join("config")));
    options.server_overrides = vec![(LanguageId::new("rust"), Some(config(&args)))];
    options.providers = vec![Arc::new(Refactors {
        id: ProviderId::parse("test.fake/refactors").unwrap(),
        args,
        commands,
    })];
    let mut ide = Ide::new(options);
    ide.open_workspace(&root).unwrap();
    ide.set_workspace_trust(true).unwrap();
    Fixture {
        _dir: dir,
        root,
        record,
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

fn select(ide: &mut Ide, id: DocumentId, needle: &str) {
    let doc = ide.document(id).unwrap();
    let byte = doc.text.text().find(needle).expect("needle");
    let start = doc.text.byte_to_char(byte);
    let end = start + needle.chars().count();
    ide.set_selection(id, Selection::new(start, end));
}

fn review(events: &[IdeEvent]) -> Option<EditProposal> {
    events.iter().find_map(|e| match e {
        IdeEvent::Review(p) => Some((**p).clone()),
        _ => None,
    })
}

fn wait_review(ide: &mut Ide, what: &str) -> EditProposal {
    let events = poll_until(ide, what, |_, events| review(events).is_some());
    review(&events).unwrap()
}

fn new_texts(p: &EditProposal) -> Vec<String> {
    p.changes
        .iter()
        .flat_map(|c| c.edits.iter().map(|e| e.new_text.clone()))
        .collect()
}

/// Requests of `method` the server received.
fn asked(f: &Fixture, method: &str) -> usize {
    fs::read_to_string(&f.record)
        .unwrap_or_default()
        .lines()
        .filter(|l| l.contains(&format!("\"method\":\"{method}\"")))
        .count()
}

const MAIN: &str =
    "mod util;\nfn main() {\n    let total = 2 * 3;\n    println!(\"{}\", total);\n}\n";

#[test]
fn availability_follows_the_table_and_the_running_server() {
    let mut f = fixture(
        &[],
        ALLOWED,
        &[("src/main.rs", MAIN), ("src/util.rs", "pub fn x() {}\n")],
    );
    let doc = open(&mut f, "src/main.rs");
    for op in [
        O::RenameSymbol,
        O::ExtractVariable,
        O::ExtractFunction,
        O::Inline,
        O::MoveFile,
    ] {
        let a = f.ide.refactor_availability(doc, op);
        assert!(a.available(), "{op:?}: {a:?}");
    }
    let safe = f.ide.refactor_availability(doc, O::SafeDelete);
    assert_eq!(safe.support, Some(S::Unsupported));
    assert_eq!(safe.disabled.as_deref(), Some("the fake server cannot"));
    let change = f.ide.refactor_availability(doc, O::ChangeSignature);
    assert_eq!(change.support, None);
    assert!(
        change
            .disabled
            .as_deref()
            .unwrap()
            .contains("fake has no change signature"),
        "{change:?}"
    );
    // Unsupported operations are refused without asking the server.
    let before = asked(&f, "textDocument/codeAction");
    assert!(f.ide.refactor(doc, O::SafeDelete).is_err());
    assert!(f.ide.refactor(doc, O::ChangeSignature).is_err());
    std::thread::sleep(Duration::from_millis(200));
    f.ide.poll(Instant::now());
    assert_eq!(asked(&f, "textDocument/codeAction"), before);
    // A file the server's filters do not cover cannot move with updates.
    fs::write(f.root.join("notes.txt"), "x").unwrap();
    assert!(
        f.ide
            .file_move_availability(&f.root.join("notes.txt"))
            .is_err()
    );
    assert!(
        f.ide
            .file_move_availability(&f.root.join("src/util.rs"))
            .is_ok()
    );
}

#[test]
fn code_action_operations_propose_the_one_matching_action() {
    let mut f = fixture(&[], ALLOWED, &[("src/main.rs", MAIN)]);
    let doc = open(&mut f, "src/main.rs");
    select(&mut f.ide, doc, "2 * 3");
    f.ide.refactor(doc, O::ExtractVariable).unwrap();
    let p = wait_review(&mut f.ide, "extract variable");
    assert_eq!(p.kind, ChangeKind::Semantic);
    assert_eq!(new_texts(&p), ["extracted"]);
    // The answer also held other kinds; only the asked kind was offered.
    assert!(f.ide.code_actions().is_none(), "proposed at once, no menu");
    select(&mut f.ide, doc, "2 * 3");
    f.ide.refactor(doc, O::Inline).unwrap();
    let p = wait_review(&mut f.ide, "inline");
    assert_eq!(new_texts(&p), ["inlined"]);
}

#[test]
fn allowlisted_commands_send_their_edit_back_for_review() {
    let mut f = fixture(&[], ALLOWED, &[("src/main.rs", MAIN)]);
    let doc = open(&mut f, "src/main.rs");
    select(&mut f.ide, doc, "2 * 3");
    f.ide.refactor(doc, O::ExtractFunction).unwrap();
    let p = wait_review(&mut f.ide, "the command's edit");
    assert_eq!(new_texts(&p), ["function_call()"]);
    assert_eq!(p.kind, ChangeKind::Semantic);
    assert!(
        p.explanation.contains("Fake refactoring"),
        "{}",
        p.explanation
    );
    assert_eq!(asked(&f, "workspace/executeCommand"), 1);
    // The edit was not applied by the server or the client.
    assert_eq!(f.ide.document(doc).unwrap().text.text(), MAIN);

    // A command no provider allowlists is listed but never run.
    select(&mut f.ide, doc, "2 * 3");
    f.ide.refactor(doc, O::ExtractType).unwrap();
    poll_until(&mut f.ide, "the menu", |ide, _| {
        ide.code_actions().is_some()
    });
    let menu = f.ide.code_actions().unwrap();
    assert_eq!(menu.len(), 1);
    assert!(
        menu[0]
            .disabled
            .as_deref()
            .unwrap()
            .contains("server command")
    );
    assert!(f.ide.choose_code_action(0).is_err());
    std::thread::sleep(Duration::from_millis(200));
    f.ide.poll(Instant::now());
    assert_eq!(asked(&f, "workspace/executeCommand"), 1);
}

#[test]
fn commands_are_allowlisted_per_server_version() {
    // The provider allows the command only from version 2.0; the fake
    // server reports 1.2.0.
    let mut f = fixture(&[], TOO_NEW, &[("src/main.rs", MAIN)]);
    let doc = open(&mut f, "src/main.rs");
    select(&mut f.ide, doc, "2 * 3");
    f.ide.refactor(doc, O::ExtractFunction).unwrap();
    poll_until(&mut f.ide, "the menu", |ide, _| {
        ide.code_actions().is_some()
    });
    assert!(f.ide.code_actions().unwrap()[0].disabled.is_some());
    assert!(f.ide.choose_code_action(0).is_err());
    assert_eq!(asked(&f, "workspace/executeCommand"), 0);
}

#[test]
fn edits_no_refactoring_asked_for_are_dropped() {
    let mut f = fixture(
        &["--after-init", "unknown"],
        ALLOWED,
        &[("src/main.rs", MAIN)],
    );
    let doc = open(&mut f, "src/main.rs");
    let events = poll_until(&mut f.ide, "the unrequested edit", |ide, _| {
        ide.refactor_unrequested_edits() > 0
    });
    assert!(review(&events).is_none());
    assert_eq!(f.ide.document(doc).unwrap().text.text(), MAIN);
}

#[test]
fn moving_a_file_updates_its_references_in_one_reviewed_change() {
    let mut f = fixture(
        &[],
        ALLOWED,
        &[("src/main.rs", MAIN), ("src/util.rs", "pub fn x() {}\n")],
    );
    let main = open(&mut f, "src/main.rs");
    let from = f.root.join("src/util.rs");
    let to = f.root.join("src/helpers.rs");
    // Refused targets.
    assert!(
        f.ide
            .move_with_references(&from, &f.root.join("src/main.rs"))
            .is_err()
    );
    assert!(
        f.ide
            .move_with_references(&from, &f.root.join("missing/x.rs"))
            .is_err()
    );
    f.ide.move_with_references(&from, &to).unwrap();
    assert!(f.ide.file_move_pending());
    let p = wait_review(&mut f.ide, "the move");
    assert_eq!(p.kind, ChangeKind::Semantic);
    assert_eq!(p.title, "Rename util.rs to helpers.rs");
    assert_eq!(new_texts(&p), ["helpers"]);
    assert_eq!(p.resources.len(), 1);
    f.ide.open_refactoring(p).unwrap();
    f.ide.apply_refactoring(&[]).unwrap();
    poll_until(&mut f.ide, "the move on disk", |_, _| {
        to.exists() && !from.exists()
    });
    assert!(
        f.ide
            .document(main)
            .unwrap()
            .text
            .text()
            .starts_with("mod helpers;")
    );
    assert_eq!(fs::read_to_string(&to).unwrap(), "pub fn x() {}\n");
}

#[test]
fn unicode_identifiers_and_stale_answers() {
    let source = "fn größe() {}\nfn main() {\n    größe();\n}\n";
    let mut f = fixture(
        &["--delay", "textDocument/codeAction=300"],
        ALLOWED,
        &[("src/main.rs", source)],
    );
    let doc = open(&mut f, "src/main.rs");
    // Rename a non-ASCII identifier through the catalogue's rename.
    select(&mut f.ide, doc, "größe");
    f.ide.refactor(doc, O::RenameSymbol).unwrap();
    poll_until(&mut f.ide, "the rename target", |ide, _| {
        ide.rename_target().is_some()
    });
    f.ide.rename("maß").unwrap();
    let p = wait_review(&mut f.ide, "the rename");
    assert!(new_texts(&p).iter().all(|t| t == "maß"), "{p:?}");
    assert_eq!(new_texts(&p).len(), 2);
    // An answer computed for an older revision is dropped.
    select(&mut f.ide, doc, "größe();");
    f.ide.refactor(doc, O::ExtractVariable).unwrap();
    f.ide.edit(doc, EditCommand::Insert("x".into()));
    let deadline = Instant::now() + Duration::from_millis(1200);
    while Instant::now() < deadline {
        let events = f.ide.poll(Instant::now());
        assert!(review(&events).is_none(), "stale answer proposed");
        std::thread::sleep(Duration::from_millis(10));
    }
}

#[test]
fn while_the_server_indexes_project_wide_operations_are_disabled_and_local_ones_are_not() {
    let mut f = fixture(
        &["--loading", "status"],
        ALLOWED,
        &[("src/main.rs", MAIN), ("src/util.rs", "pub fn x() {}\n")],
    );
    let doc = open(&mut f, "src/main.rs");
    for op in [O::RenameSymbol, O::Inline, O::MoveFile] {
        let a = f.ide.refactor_availability(doc, op);
        assert!(
            a.disabled
                .as_deref()
                .is_some_and(|d| d.contains("loading the project")),
            "{op:?}: {a:?}"
        );
    }
    // Extracting inside the open document does not depend on the index.
    for op in [O::ExtractVariable, O::ExtractFunction] {
        let a = f.ide.refactor_availability(doc, op);
        assert!(a.available(), "{op:?}: {a:?}");
    }
    let from = f.root.join("src/util.rs");
    let refused = f
        .ide
        .move_with_references(&from, &f.root.join("src/helpers.rs"))
        .unwrap_err();
    assert!(refused.contains("loading the project"), "{refused}");
    assert!(from.exists(), "nothing moved");
}

/// Entries whose menu only the server's own client opens: the actions
/// inside are listed, the chosen one is resolved and reviewed, and the
/// client command is never sent (P4-035).
#[test]
fn a_grouped_action_lists_what_is_inside_and_proposes_the_chosen_one() {
    let mut f = fixture(&[], &[], &[("src/main.rs", MAIN)]);
    let doc = open(&mut f, "src/main.rs");
    let titles = |ide: &Ide| -> Vec<String> {
        let menu = ide.code_actions().unwrap_or_default();
        menu.into_iter().map(|a| a.title).collect()
    };
    for (choice, method, text) in [
        (1, "codeAction/resolve", "FIXED"),
        (2, "codeAction/resolveFixAll", "Document"),
    ] {
        select(&mut f.ide, doc, "2 * 3");
        f.ide.refactor(doc, O::Convert).unwrap();
        // The only match opens at once.
        poll_until(&mut f.ide, "the group", |ide, _| {
            ide.code_action_group().is_some()
        });
        assert_eq!(f.ide.code_action_group(), Some("Convert number"));
        assert_eq!(
            titles(&f.ide),
            ["Convert to hex", "Convert to binary", "In this file"]
        );
        let before = asked(&f, method);
        assert!(f.ide.choose_code_action(9).is_err());
        assert!(f.ide.choose_code_action(choice).unwrap().is_empty());
        let p = wait_review(&mut f.ide, "the chosen action");
        assert_eq!(new_texts(&p), [text]);
        assert_eq!(p.kind, ChangeKind::Semantic);
        assert_eq!(asked(&f, method), before + 1);
        assert!(f.ide.code_actions().is_none());
    }
    assert_eq!(f.ide.document(doc).unwrap().text.text(), MAIN);

    // A menu in another shape is said to be one, not opened or guessed.
    f.ide.refactor(doc, O::ExtractConstant).unwrap();
    poll_until(&mut f.ide, "the menu", |ide, _| {
        ide.code_actions().is_some()
    });
    let menu = f.ide.code_actions().unwrap();
    assert!(!menu[0].opens);
    assert!(menu[0].disabled.as_deref().unwrap().contains("no list"));
    let before = asked(&f, "codeAction/resolve");
    assert!(f.ide.choose_code_action(0).is_err());

    // An edit ends an open group: its actions were for the old text.
    f.ide.refactor(doc, O::Convert).unwrap();
    poll_until(&mut f.ide, "the group", |ide, _| {
        ide.code_action_group().is_some()
    });
    f.ide.edit(doc, EditCommand::Insert("x".into()));
    assert!(f.ide.code_actions().is_none());
    assert_eq!(asked(&f, "codeAction/resolve"), before);
    assert_eq!(asked(&f, "workspace/executeCommand"), 0);
}
