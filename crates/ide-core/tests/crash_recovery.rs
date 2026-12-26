//! P4-040: Sorite killed at a random moment while every store is being
//! written. A second process works and tells what is safely stored; this
//! one kills it, opens the same folders and checks that nothing it was
//! told is lost and that nothing half-written is taken for the truth.
//!
//! `SORITE_CRASH_ROUNDS` sets how often (8 by default), and
//! `SORITE_CRASH_SEED` repeats a run.

use std::collections::BTreeSet;
use std::fs;
use std::io::{BufRead, BufReader, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

use ide_core::ai_workbench::ActivationCause;
use ide_core::config::ConfigPaths;
use ide_core::conversation_store::{ConversationId, TurnKind};
use ide_core::recovery::RecoveryLimits;
use ide_core::runconfig::{RunConfiguration, RunKind, Scope};
use ide_core::text::{EditCommand, Selection};
use ide_core::workspace_session::{EditorSession, GroupSession, TabSession};
use ide_core::{Ide, IdeEvent, IdeOptions};

const BASE: &str = "SORITE_CRASH_BASE";
const AI: &str = "[ai]\n\n[[ai.providers]]\nid = \"local\"\nkind = \"local\"\nbase_url = \"http://127.0.0.1:9/v1\"\nmodels = [\"small\"]\n\n[ai.routes]\nchat = \"local/small\"\n";

fn ide(base: &Path) -> Ide {
    let mut options = IdeOptions::new(ConfigPaths::at(base.join("config")));
    options.recovery = RecoveryLimits {
        debounce: Duration::ZERO,
        ..RecoveryLimits::default()
    };
    let mut ide = Ide::new(options);
    ide.open_workspace(&base.join("project")).unwrap();
    ide.activate_ai_workbench(ActivationCause::ConversationTab)
        .unwrap();
    ide
}

/// Everything running has finished. Returns what the person was told.
fn settle(ide: &mut Ide) -> Vec<String> {
    let mut said = Vec::new();
    for _ in 0..2 {
        for event in ide.poll(Instant::now()) {
            if let IdeEvent::Notice(n) = event {
                said.push(n.text().to_owned());
            }
        }
        ide.wait_for_background(Duration::from_secs(10));
    }
    said
}

/// Text of step `n`: long enough that a half-written copy would show.
fn text(kind: &str, n: u32) -> String {
    let line = format!("{kind} {n}\n");
    line.repeat(400 + (n as usize % 7) * 300)
}

/// The step a complete text belongs to; `None` for anything half-written.
fn step(kind: &str, found: &str) -> Option<u32> {
    let n = found
        .lines()
        .next()?
        .strip_prefix(kind)?
        .trim()
        .parse()
        .ok()?;
    (found == text(kind, n)).then_some(n)
}

/// The process that is killed. Prints `<what> <n>` once that is stored.
#[test]
#[ignore = "started by the test that kills it"]
fn works_until_it_is_killed() {
    let Some(base) = std::env::var_os(BASE).map(PathBuf::from) else {
        return;
    };
    let root = base.join("project");
    let mut ide = ide(&base);
    let tell = |line: String| {
        let mut out = std::io::stdout();
        writeln!(out, "@{line}").unwrap();
        out.flush().unwrap();
    };
    let unsaved = ide.open_file(&root.join("unsaved.txt")).unwrap();
    let saved = ide.open_file(&root.join("saved.txt")).unwrap();
    let talk = ide.conversation_start("turn 0").unwrap();
    ide.conversations_flush();
    tell(format!("talk {}", talk.as_str()));
    let replace = |ide: &mut Ide, id, to: String| {
        let end = ide.document(id).unwrap().text.len_chars();
        ide.set_selection(
            id,
            Selection {
                anchor: 0,
                head: end,
            },
        );
        ide.edit(id, EditCommand::Type(to));
    };
    for n in 1.. {
        replace(&mut ide, unsaved, text("unsaved", n));
        settle(&mut ide);
        tell(format!("unsaved {n}"));
        replace(&mut ide, saved, text("saved", n));
        ide.save(saved).unwrap();
        tell(format!("saved {n}"));
        ide.conversation_append(&talk, TurnKind::Answer, &format!("turn {n}"))
            .unwrap();
        ide.conversations_flush();
        tell(format!("turn {n}"));
        ide.set_theme(if n.is_multiple_of(2) {
            "builtin.dark"
        } else {
            "builtin.light"
        })
        .unwrap();
        ide.toggle_breakpoint(&root.join("saved.txt"), 1 + n % 50)
            .unwrap();
        let mut run = RunConfiguration::new(format!("r{}", n % 9), "Run", RunKind::Custom);
        run.description = n.to_string();
        run.program = Some("echo".into());
        ide.save_run_configuration(run, Scope::Private, None)
            .unwrap();
        ide.store_session(EditorSession {
            groups: vec![GroupSession {
                tabs: vec![TabSession::File {
                    path: root.join("saved.txt"),
                    cursor: Some((n, 0)),
                    top_line: 0,
                    folds: Vec::new(),
                }],
                pinned: 0,
                active: Some(0),
            }],
            ..EditorSession::default()
        });
    }
}

/// What the killed process said was stored.
#[derive(Debug, Default)]
struct Told {
    unsaved: u32,
    saved: u32,
    turn: u32,
    talk: Option<String>,
}

fn work_and_kill(base: &Path, after: Duration) -> Told {
    let mut child = Command::new(std::env::current_exe().unwrap())
        .args([
            "--ignored",
            "--exact",
            "works_until_it_is_killed",
            "--nocapture",
        ])
        .env(BASE, base)
        .stdout(Stdio::piped())
        .stderr(fs::File::create(base.join("stderr.txt")).unwrap())
        .spawn()
        .unwrap();
    let mut out = BufReader::new(child.stdout.take().unwrap());
    let mut told = Told::default();
    let mut read = |line: &str| {
        // The test harness may print before the first `@` on its line.
        let Some((_, said)) = line.trim_end().split_once('@') else {
            return;
        };
        match said.split_once(' ') {
            Some(("unsaved", n)) => told.unsaved = n.parse().unwrap_or(told.unsaved),
            Some(("saved", n)) => told.saved = n.parse().unwrap_or(told.saved),
            Some(("turn", n)) => told.turn = n.parse().unwrap_or(told.turn),
            Some(("talk", id)) => told.talk = Some(id.to_owned()),
            _ => {}
        }
    };
    // The clock starts when it works, not while it starts.
    let mut line = String::new();
    while !line.contains("@talk") {
        line.clear();
        assert!(out.read_line(&mut line).unwrap() > 0, "it never started");
        read(&line);
    }
    let killer = std::thread::spawn(move || {
        std::thread::sleep(after);
        // It works until it is killed: a process that ended by itself
        // would make every later check pass without testing anything.
        let ended = child.try_wait().unwrap();
        child.kill().unwrap();
        child.wait().unwrap();
        ended
    });
    // Only whole lines count: the last may be cut.
    loop {
        line.clear();
        if out.read_line(&mut line).unwrap() == 0 {
            break;
        }
        if line.ends_with('\n') {
            read(&line);
        }
    }
    let ended = killer.join().unwrap();
    assert_eq!(
        ended,
        None,
        "it ended by itself: {}",
        fs::read_to_string(base.join("stderr.txt")).unwrap()
    );
    told
}

fn files(dir: &Path) -> BTreeSet<PathBuf> {
    let mut out = BTreeSet::new();
    let mut open = vec![dir.to_path_buf()];
    while let Some(d) = open.pop() {
        for e in fs::read_dir(d).unwrap().flatten() {
            if e.file_type().unwrap().is_dir() {
                open.push(e.path());
            } else {
                out.insert(e.path());
            }
        }
    }
    out
}

#[test]
fn being_killed_at_any_moment_loses_nothing_that_was_stored() {
    let env = |name: &str| std::env::var(name).ok().and_then(|v| v.parse::<u64>().ok());
    let rounds = env("SORITE_CRASH_ROUNDS").unwrap_or(8);
    let seed = env("SORITE_CRASH_SEED").unwrap_or_else(|| {
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_millis() as u64
    });
    eprintln!("SORITE_CRASH_SEED={seed}");
    let mut random = seed | 1;
    let dir = tempfile::tempdir().unwrap();
    let base = ide_core::workspace::canonicalize(dir.path()).unwrap();
    let root = base.join("project");
    fs::create_dir_all(&root).unwrap();
    fs::create_dir_all(base.join("config")).unwrap();
    fs::write(base.join("config/settings.toml"), AI).unwrap();
    fs::write(root.join("unsaved.txt"), "on disk\n").unwrap();
    fs::write(root.join("saved.txt"), text("saved", 0)).unwrap();
    {
        let mut first = ide(&base);
        first.set_workspace_trust(true).unwrap();
    }
    let mut parts = 0;
    for round in 0..rounds {
        // xorshift: enough to spread the moments.
        random ^= random << 13;
        random ^= random >> 7;
        random ^= random << 17;
        let after = Duration::from_micros(random % 400_000);
        fs::write(root.join("saved.txt"), text("saved", 0)).unwrap();
        let told = work_and_kill(&base, after);
        let at = format!("round {round}, killed after {after:?}, {told:?}");

        let mut ide = ide(&base);
        let said = settle(&mut ide);
        // The unsaved text: whole, and at least as new as the last told.
        let records = ide.recoverable().to_vec();
        let mut best = None;
        for r in &records {
            let id = ide.recover(&r.key).unwrap_or_else(|e| panic!("{at}: {e}"));
            let found = ide.document(id).unwrap().text.text();
            if r.path.ends_with("unsaved.txt") {
                let n = step("unsaved", &found);
                assert!(n.is_some(), "{at}: a half-written copy was offered");
                best = best.max(n);
            } else {
                assert!(
                    step("saved", &found).is_some(),
                    "{at}: {}",
                    r.path.display()
                );
            }
        }
        assert!(
            told.unsaved == 0 || best >= Some(told.unsaved),
            "{at}: {best:?}"
        );
        // The saved file: one whole version.
        let disk = fs::read_to_string(root.join("saved.txt")).unwrap();
        let n = step("saved", &disk);
        assert!(n >= Some(told.saved), "{at}: saved.txt is {n:?}");
        assert_eq!(
            fs::read_to_string(root.join("unsaved.txt")).unwrap(),
            "on disk\n"
        );
        // The conversation: every turn told, in order.
        let talk = ConversationId::parse(told.talk.as_deref().unwrap()).unwrap();
        let turns = ide.conversation_turns(&talk, 0, 10_000).unwrap().turns;
        assert!(turns.len() > told.turn as usize, "{at}: {}", turns.len());
        for (i, t) in turns.iter().enumerate() {
            assert_eq!(t.text, format!("turn {i}"), "{at}");
        }
        assert_eq!(ide.conversation_problems(), Vec::<String>::new(), "{at}");
        // The person's choices: readable, and the folder still trusted.
        assert!(ide.settings().ai.is_some(), "{at}: the settings were lost");
        assert!(ide.workspace().unwrap().trust().is_trusted(), "{at}");
        assert_eq!(ide.breakpoint_problems(), Vec::<String>::new(), "{at}");
        assert_eq!(ide.restore_session().notice, None, "{at}");
        // Nothing is left lying in the project, but for one case: killed
        // while the system copied the text, the file holds a part of it
        // that may be all there is. The person is told where it is.
        for left in files(&root) {
            let name = left.file_name().unwrap().to_string_lossy();
            if name == "saved.txt" || name == "unsaved.txt" {
                continue;
            }
            let part = fs::read_to_string(&left).unwrap();
            assert!(
                !part.is_empty() && step("saved", &part).is_none(),
                "{at}: {name} holds a whole version"
            );
            let whole = (told.saved..=told.saved + 1).any(|n| text("saved", n).starts_with(&part));
            assert!(whole, "{at}: {name} is no part of the text being saved");
            assert!(
                said.iter().any(|s| s.contains(&*name)),
                "{at}: nobody was told of {name}: {said:?}"
            );
            parts += 1;
            fs::remove_file(&left).unwrap();
        }
        for r in &records {
            ide.discard_recovery(&r.key);
        }
        for id in ide.documents().map(|d| d.id).collect::<Vec<_>>() {
            let _ = ide.close_document(id, true);
        }
        settle(&mut ide);
    }
    let left: Vec<PathBuf> = files(&base.join("config"))
        .into_iter()
        .filter(|p| p.to_string_lossy().ends_with(".sorite-save"))
        .collect();
    assert_eq!(left, Vec::<PathBuf>::new(), "temporary files pile up");
    eprintln!("{rounds} kills, {parts} left a part of a text");
}
