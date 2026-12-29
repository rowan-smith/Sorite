//! P4-040: every file Sorite keeps for a person, damaged in several ways.
//! Sorite still opens the folder and edits and saves in it, says what it
//! could not read, and never writes over a damaged file that held
//! something the person chose: its bytes stay where they are or are set
//! aside under another name.

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

use ide_core::ai_workbench::ActivationCause;
use ide_core::config::ConfigPaths;
use ide_core::credentials::{CredentialChoice, MemoryStore};
use ide_core::recovery::RecoveryLimits;
use ide_core::runconfig::{RunConfiguration, RunKind, Scope};
use ide_core::services::synthetic::KIND;
use ide_core::text::{EditCommand, Selection};
use ide_core::workspace_session::{EditorSession, GroupSession, TabSession};
use ide_core::{Ide, IdeEvent, IdeOptions};

const AI: &str = "[ai]\n\n[[ai.providers]]\nid = \"local\"\nkind = \"local\"\nbase_url = \"http://127.0.0.1:9/v1\"\nmodels = [\"small\"]\n\n[ai.routes]\nchat = \"local/small\"\n";

fn settle(ide: &mut Ide, said: &mut Vec<String>) {
    for _ in 0..2 {
        let mut events = ide.poll(Instant::now());
        events.extend(ide.wait_for_background(Duration::from_secs(10)));
        said.extend(events.into_iter().filter_map(|e| match e {
            IdeEvent::Notice(n) => Some(n.text().to_owned()),
            _ => None,
        }));
    }
}

/// Open the folder and use every store once, as a person would.
/// Everything Sorite said, by notice or in a view's list of problems.
fn work(base: &Path, turn: u32) -> Vec<String> {
    let root = base.join("project");
    let mut options = IdeOptions::new(ConfigPaths::at(base.join("config")));
    options.recovery = RecoveryLimits {
        debounce: Duration::ZERO,
        ..RecoveryLimits::default()
    };
    let mut ide = Ide::new(options);
    ide.open_workspace(&root).unwrap();
    let mut said = Vec::new();
    settle(&mut ide, &mut said);
    said.extend(ide.restore_session().notice);
    if ide
        .activate_ai_workbench(ActivationCause::ConversationTab)
        .is_ok()
    {
        settle(&mut ide, &mut said);
        for c in ide.conversation_list(false, false) {
            if let Err(e) = ide.conversation_turns(&c.id, 0, 100) {
                said.push(e);
            }
        }
        if let Err(e) = ide.conversation_start(&format!("turn {turn}")) {
            said.push(e);
        }
        ide.conversations_flush();
        said.extend(ide.conversation_problems());
    }
    let mut run = RunConfiguration::new(format!("r{turn}"), "Run", RunKind::Custom);
    run.description = turn.to_string();
    run.program = Some("echo".into());
    if let Err(e) = ide.save_run_configuration(run, Scope::Private, None) {
        said.extend(e.into_iter().map(|i| i.message));
    }
    if let Err(e) = ide.toggle_breakpoint(&root.join("a.txt"), turn) {
        said.push(format!("{e:?}"));
    }
    said.extend(ide.breakpoint_problems().iter().cloned());
    if let Err(e) = ide.set_theme(if turn.is_multiple_of(2) {
        "builtin.dark"
    } else {
        "builtin.light"
    }) {
        said.push(format!("{e:?}"));
    }
    if let Err(e) = ide.set_workspace_trust(true) {
        said.push(format!("{e:?}"));
    }
    // The work itself never depends on a store.
    let id = ide.open_file(&root.join("a.txt")).unwrap();
    let end = ide.document(id).unwrap().text.len_chars();
    ide.set_selection(
        id,
        Selection {
            anchor: 0,
            head: end,
        },
    );
    ide.edit(id, EditCommand::Type(format!("version {turn}\n")));
    ide.save(id).unwrap();
    assert_eq!(
        fs::read_to_string(root.join("a.txt")).unwrap(),
        format!("version {turn}\n")
    );
    let id = ide.open_file(&root.join("b.txt")).unwrap();
    ide.edit(id, EditCommand::Type(format!("unsaved {turn}\n")));
    settle(&mut ide, &mut said);
    ide.store_session(EditorSession {
        groups: vec![GroupSession {
            tabs: vec![TabSession::File {
                path: root.join("a.txt"),
                cursor: Some((turn, 0)),
                top_line: 0,
                folds: Vec::new(),
            }],
            pinned: 0,
            active: Some(0),
        }],
        ..EditorSession::default()
    });
    settle(&mut ide, &mut said);
    said.extend(ide.take_notices().iter().map(|n| format!("{n:?}")));
    // As the application does: a write under way finishes before the
    // folder is looked at.
    ide.shutdown();
    said
}

fn files(dir: &Path) -> BTreeMap<PathBuf, Vec<u8>> {
    let mut out = BTreeMap::new();
    let mut open = vec![dir.to_path_buf()];
    while let Some(d) = open.pop() {
        for e in fs::read_dir(d).unwrap().flatten() {
            if e.file_type().unwrap().is_dir() {
                open.push(e.path());
            } else {
                out.insert(e.path(), fs::read(e.path()).unwrap_or_default());
            }
        }
    }
    out
}

fn put(all: &BTreeMap<PathBuf, Vec<u8>>, base: &Path) {
    for dir in ["config", "project"] {
        let _ = fs::remove_dir_all(base.join(dir));
        fs::create_dir_all(base.join(dir)).unwrap();
    }
    for (path, bytes) in all {
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, bytes).unwrap();
    }
}

/// `bytes` as a crash, a bad disk or a wrong tool leaves them.
fn damages(bytes: &[u8]) -> [(&'static str, Vec<u8>); 5] {
    let mut flipped = bytes.to_vec();
    flipped[bytes.len() / 2] ^= 0x80;
    let noise = (0..5000u32).map(|i| (i * 7919 % 251) as u8).collect();
    [
        ("empty", Vec::new()),
        ("half", bytes[..bytes.len() / 2].to_vec()),
        ("noise", noise),
        ("zeros", vec![0; bytes.len()]),
        ("one bit", flipped),
    ]
}

#[test]
fn no_damaged_store_stops_the_work_or_is_written_over() {
    let dir = tempfile::tempdir().unwrap();
    let base = ide_core::workspace::canonicalize(dir.path()).unwrap();
    let root = base.join("project");
    fs::create_dir_all(&root).unwrap();
    fs::create_dir_all(base.join("config")).unwrap();
    fs::write(base.join("config/settings.toml"), AI).unwrap();
    fs::write(root.join("a.txt"), "a\n").unwrap();
    fs::write(root.join("b.txt"), "b\n").unwrap();
    work(&base, 1);
    // Whole files say nothing.
    assert_eq!(work(&base, 2), Vec::<String>::new());
    let mut whole = files(&base);
    whole.retain(|p, _| p.extension().is_none_or(|e| e != "lock"));
    let mut tried = Vec::new();
    for (path, bytes) in &whole {
        if path.parent() == Some(&root) || bytes.is_empty() {
            continue;
        }
        let name = path.strip_prefix(base.join("config")).unwrap();
        let name = name.to_string_lossy().replace('\\', "/");
        tried.push(name.split('/').next().unwrap().to_owned());
        for (how, damaged) in damages(bytes) {
            put(&whole, &base);
            fs::write(path, &damaged).unwrap();
            // Opens, edits and saves whatever is damaged.
            let said = work(&base, 3);
            let at = format!("{name}, {how}: {said:?}");
            // An empty settings file is a valid one with nothing in it.
            let valid = how == "empty" && name.ends_with(".toml");
            // Made again from the project: nothing to tell or keep.
            let made_again = name.starts_with("cache/");
            // The view that lists them says it (recent_projects.rs).
            let in_its_view = name == "recent-projects.toml";
            if !valid && !made_again && !in_its_view {
                assert!(!said.is_empty(), "nothing was said: {at}");
            }
            // The editors that were open are written with every change;
            // everything else a person chose or wrote is kept.
            if !valid && !made_again && !name.starts_with("sessions/") {
                assert!(
                    files(&base).values().any(|b| *b == damaged),
                    "the damaged file is gone: {at}"
                );
            }
        }
    }
    tried.dedup();
    assert_eq!(
        tried,
        [
            "breakpoints.toml",
            "cache",
            "conversations",
            "recent-projects.toml",
            "recovery",
            "run-configurations.toml",
            "sessions",
            "settings.toml",
            "trust.toml"
        ]
    );
}

const EXTENSION: &str = r#"
manifest_version = 4
id = "example.fakelang"
name = "Fakelang"
version = "1.0.0"
publisher = "example"
permissions = [
  { name = "process.languageServer", reason = "Runs the server you installed" },
]

[host]
api = "^0.1"

[[contributes.languages]]
id = "fakelang"
name = "Fakelang"
extensions = ["fakelang"]

[[contributes.adapters]]
id = "server"
kind = "language-server"
languages = ["fakelang"]
tool = "fake-ls"
"#;

/// Use what is kept for services, passwords, extensions and tools once.
/// Everything Sorite said.
fn work_with_services(base: &Path, turn: u32) -> Vec<String> {
    let mut options = IdeOptions::new(ConfigPaths::at(base.join("config")));
    options.credentials = CredentialChoice::Store(Arc::new(MemoryStore::default()));
    let mut ide = Ide::new(options);
    ide.register_synthetic_service();
    let mut said = Vec::new();
    // Shown with the list at the start; opening a folder begins it anew.
    said.extend(ide.recent_projects_problem().map(str::to_owned));
    ide.open_workspace(&base.join("project")).unwrap();
    settle(&mut ide, &mut said);
    ide.open_credentials();
    let deadline = Instant::now() + Duration::from_secs(10);
    while !ide.credential_status().loaded {
        assert!(Instant::now() < deadline, "the saved secrets never loaded");
        settle(&mut ide, &mut said);
        std::thread::sleep(Duration::from_millis(2));
    }
    let mut tell = |what: &str, done: Result<(), String>| {
        if let Err(e) = done {
            said.push(format!("{what}: {e}"));
        }
    };
    tell(
        "a service",
        ide.add_service_connection(KIND, "local", &format!("Farm {turn}"), BTreeMap::new())
            .map(|_| ()),
    );
    tell(
        "an override",
        ide.set_tool_override("cargo", Some(&std::env::current_exe().unwrap())),
    );
    tell(
        "a suggestion",
        ide.never_suggest_extension(&format!("example.x{turn}")),
    );
    if ide
        .extensions()
        .get("example.fakelang")
        .is_some_and(|r| !r.is_enabled())
    {
        tell("a grant", ide.grant_extension("example.fakelang", true));
    }
    tell(
        "a secret",
        ide.set_run_secret(&format!("s{turn}"), Some("kiwi".into())),
    );
    settle(&mut ide, &mut said);
    said.extend(ide.service_connections_problem().map(str::to_owned));
    said.extend(ide.credential_status().problem.clone());
    said.extend(ide.take_notices().iter().map(|n| format!("{n:?}")));
    ide.shutdown();
    said
}

/// The same for what is kept outside the editor's own stores (P4H-014).
#[test]
fn no_damaged_choice_of_services_or_extensions_is_written_over() {
    let dir = tempfile::tempdir().unwrap();
    let base = ide_core::workspace::canonicalize(dir.path()).unwrap();
    let extension = base.join("config/extensions/fakelang");
    fs::create_dir_all(&extension).unwrap();
    fs::create_dir_all(base.join("project")).unwrap();
    fs::write(extension.join("extension.toml"), EXTENSION).unwrap();
    work_with_services(&base, 1);
    assert_eq!(work_with_services(&base, 2), Vec::<String>::new());
    let mut whole = files(&base);
    whole.retain(|p, _| p.extension().is_none_or(|e| e != "lock"));
    let mut tried = Vec::new();
    let mut wrong = Vec::new();
    for (path, bytes) in &whole {
        let name = path.strip_prefix(base.join("config")).unwrap();
        let name = name.to_string_lossy().replace('\\', "/");
        if name.contains('/') || bytes.is_empty() {
            continue;
        }
        tried.push(name.clone());
        for (how, damaged) in damages(bytes) {
            put(&whole, &base);
            fs::write(path, &damaged).unwrap();
            let said = work_with_services(&base, 3);
            // An empty file is a valid one with nothing in it.
            if how == "empty" {
                continue;
            }
            if said.is_empty() {
                wrong.push(format!("{name}, {how}: nothing was said"));
            }
            if !files(&base).values().any(|b| *b == damaged) {
                wrong.push(format!("{name}, {how}: the damaged file is gone: {said:?}"));
            }
        }
    }
    assert!(wrong.is_empty(), "{wrong:#?}");
    assert_eq!(
        tried,
        [
            "credentials.toml",
            "extension-grants.toml",
            "extension-installs.toml",
            "extension-suggestions.toml",
            "recent-projects.toml",
            "service-connections.toml",
            "toolchains.toml"
        ]
    );
}

/// Works in a folder whose disk takes no more. Tells what it was told.
#[cfg(unix)]
#[test]
#[ignore = "started by the test that fills the disk"]
fn works_on_a_full_disk() {
    let Some(base) = std::env::var_os("SORITE_FULL_BASE").map(PathBuf::from) else {
        return;
    };
    let root = base.join("project");
    let mut options = IdeOptions::new(ConfigPaths::at(base.join("config")));
    options.recovery = RecoveryLimits {
        debounce: Duration::ZERO,
        ..RecoveryLimits::default()
    };
    let mut ide = Ide::new(options);
    ide.open_workspace(&root).unwrap();
    let mut said = Vec::new();
    settle(&mut ide, &mut said);
    let big = "a line that has to go somewhere\n".repeat(4000);

    let id = ide.open_file(&root.join("a.txt")).unwrap();
    ide.edit(id, EditCommand::Type(big.clone()));
    let why = ide.save(id).unwrap_err();
    println!("@save: {why}");
    // The text is still there, unsaved, and can be edited on.
    let doc = ide.document(id).unwrap();
    assert!(doc.is_dirty() && doc.text.text().starts_with(&big));
    ide.edit(id, EditCommand::Type("more\n".into()));
    settle(&mut ide, &mut said);
    for s in said.drain(..) {
        println!("@copy: {s}");
    }
    // A save on its thread says the same.
    ide.save_async(id).unwrap();
    settle(&mut ide, &mut said);
    assert!(ide.document(id).unwrap().is_dirty());

    ide.activate_ai_workbench(ActivationCause::ConversationTab)
        .unwrap();
    match ide.conversation_start(&big) {
        Ok(talk) => {
            ide.conversations_flush();
            // Shown although it is not stored.
            let turns = ide.conversation_turns(&talk, 0, 10).unwrap().turns;
            assert_eq!(turns[0].text, big);
        }
        Err(why) => println!("@refused: {why}"),
    }
    let mut run = RunConfiguration::new("full", "Full", RunKind::Custom);
    run.program = Some("echo".into());
    run.description = big[..4000].into();
    if let Err(e) = ide.save_run_configuration(run, Scope::Private, None) {
        println!("@run: {:?}", e[0].message);
    }
    settle(&mut ide, &mut said);
    for line in 1..200 {
        if let Err(e) = ide.toggle_breakpoint(&root.join("b.txt"), line) {
            println!("@breakpoint: {e}");
            break;
        }
    }
    for p in ide.breakpoint_problems() {
        println!("@breakpoint: {p}");
    }
    ide.set_theme("builtin.light").unwrap();
    settle(&mut ide, &mut said);
    for s in said {
        println!("@notice: {s}");
    }
    println!("@done");
}

/// The disk is full: nothing that was stored is lost or cut short, every
/// refusal is told, and the unsaved text stays in the editor. The limit on
/// a file's size stands in for the disk (a write stops in the middle, as
/// on a full disk); `SORITE_SMALL_DISK` names a small file system to fill
/// for real.
#[cfg(unix)]
#[test]
fn a_full_disk_loses_nothing_that_was_stored() {
    use std::process::Command;
    let small = std::env::var_os("SORITE_SMALL_DISK").map(PathBuf::from);
    let dir = match &small {
        Some(at) => tempfile::tempdir_in(at),
        None => tempfile::tempdir(),
    }
    .unwrap();
    let base = ide_core::workspace::canonicalize(dir.path()).unwrap();
    let root = base.join("project");
    fs::create_dir_all(&root).unwrap();
    fs::create_dir_all(base.join("config")).unwrap();
    fs::write(base.join("config/settings.toml"), AI).unwrap();
    fs::write(root.join("a.txt"), "a\n").unwrap();
    fs::write(root.join("b.txt"), "b\n".repeat(300)).unwrap();
    work(&base, 1);
    let whole = files(&base);
    let exe = std::env::current_exe().unwrap();
    // Blocks of 512 or 1024 bytes a file may have.
    let limits: &[&str] = if small.is_some() {
        &["unlimited"]
    } else {
        &["0", "1", "8"]
    };
    for limit in limits {
        put(&whole, &base);
        let filler = base.join("filler");
        if small.is_some() {
            let mut f = fs::File::create(&filler).unwrap();
            for size in [1 << 16, 1] {
                while std::io::Write::write_all(&mut f, &vec![0; size]).is_ok() {}
            }
        }
        let out = Command::new("sh")
            .args([
                "-c",
                "trap '' XFSZ; ulimit -f \"$1\"; shift; exec \"$@\"",
                "sh",
            ])
            .arg(limit)
            .arg(&exe)
            .args([
                "--ignored",
                "--exact",
                "works_on_a_full_disk",
                "--nocapture",
            ])
            .env("SORITE_FULL_BASE", &base)
            .output()
            .unwrap();
        let said = String::from_utf8_lossy(&out.stdout);
        let at = format!(
            "limit {limit}:\n{said}\n{}",
            String::from_utf8_lossy(&out.stderr)
        );
        println!("{at}");
        assert!(out.status.success() && said.contains("@done"), "{at}");
        let mut told = vec!["@save: ", "@copy: ", " is not saved: "];
        // Small files may still fit where a long text does not.
        let nothing_fits = *limit == "0";
        if nothing_fits {
            told.extend(["@run: ", "@breakpoint: ", "the settings: "]);
        }
        for what in told {
            assert!(said.contains(what), "no word of {what}: {at}");
        }
        let _ = fs::remove_file(&filler);
        // What was there is there, whole.
        let after = files(&base);
        for (path, bytes) in &whole {
            let name = path.strip_prefix(&base).unwrap().to_string_lossy();
            // Made again from the project, locks, and what may change.
            if name.contains("/cache/") || name.ends_with(".lock") || name.ends_with(".saves") {
                continue;
            }
            // Written again whole, if it fitted: read back below.
            if !nothing_fits && name.starts_with("config") {
                assert!(after.contains_key(path), "{name} is gone: {at}");
                continue;
            }
            assert_eq!(after.get(path), Some(bytes), "{name} changed: {at}");
        }
        // With room again, everything goes on.
        assert_eq!(work(&base, 2), Vec::<String>::new(), "{at}");
        assert!(
            files(&root)
                .keys()
                .all(|p| !p.to_string_lossy().ends_with(".sorite-save")),
            "{at}"
        );
    }
}
