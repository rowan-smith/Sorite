//! P4-040: hours of ordinary work in one session, with what the process
//! holds written down as it goes. Files are opened, edited, undone, saved
//! and closed; the folder is searched, a terminal and a task run, Git
//! looks again, a conversation grows and is deleted, settings change, the
//! language server is stopped and started.
//!
//! `SORITE_SOAK_MINUTES` (2 by default) says how long, `SORITE_SOAK_LOG`
//! where the table goes. Memory is written down and not judged here;
//! open files, threads and processes must not grow.

use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::{Duration, Instant};

use ide_core::ai_workbench::ActivationCause;
use ide_core::config::ConfigPaths;
use ide_core::conversation_store::TurnKind;
use ide_core::languages::LanguageId;
use ide_core::languages::lsp::{ServerConfig, ServerReadiness, ServiceState};
use ide_core::search::{SearchLimits, SearchQuery, SearchState};
use ide_core::tasks::{RunState, TaskConfig};
use ide_core::text::EditCommand;
use ide_core::{Ide, IdeOptions};

#[path = "tests_support/held.rs"]
mod held;
use held::{Held, held};

const AI: &str = "[ai]\n\n[[ai.providers]]\nid = \"local\"\nkind = \"local\"\nbase_url = \"http://127.0.0.1:9/v1\"\nmodels = [\"small\"]\n\n[ai.routes]\nchat = \"local/small\"\n";
const FILES: usize = 200;
const OPEN: usize = 8;

fn fake_server() -> PathBuf {
    let exe = std::env::current_exe().unwrap();
    let dir = exe.parent().unwrap().parent().unwrap();
    let path = dir.join(format!("ide-fake-lsp{}", std::env::consts::EXE_SUFFIX));
    if !path.exists() {
        let mut build = Command::new(env!("CARGO"));
        build.args(["build", "-p", "ide-languages", "--bin", "ide-fake-lsp"]);
        if !cfg!(debug_assertions) {
            build.arg("--release");
        }
        assert!(build.status().unwrap().success());
    }
    // Without it the session would run to its end with no language server.
    assert!(path.is_file(), "no {}", path.display());
    path
}

fn git(root: &Path, args: &[&str]) {
    let out = Command::new("git")
        .args(["-c", "user.name=t", "-c", "user.email=t@example.invalid"])
        .args(args)
        .current_dir(root)
        .output()
        .unwrap();
    assert!(out.status.success(), "{args:?}: {out:?}");
}

fn wait(ide: &mut Ide, what: &str, mut done: impl FnMut(&mut Ide) -> bool) {
    let deadline = Instant::now() + Duration::from_secs(30);
    loop {
        ide.poll(Instant::now());
        if done(ide) {
            return;
        }
        assert!(Instant::now() < deadline, "timed out: {what}");
        std::thread::sleep(Duration::from_millis(2));
    }
}

fn median(rows: &[Held], of: impl Fn(&Held) -> u64) -> u64 {
    let mut values: Vec<u64> = rows.iter().map(of).collect();
    values.sort_unstable();
    values[values.len() / 2]
}

#[test]
#[ignore = "runs for minutes or hours; see SORITE_SOAK_MINUTES"]
fn hours_of_work_hold_no_more_than_minutes() {
    let minutes: f64 =
        std::env::var("SORITE_SOAK_MINUTES").map_or(2.0, |m| m.parse().expect("a number"));
    let dir = tempfile::tempdir().unwrap();
    let base = ide_core::workspace::canonicalize(dir.path()).unwrap();
    let root = base.join("project");
    fs::create_dir_all(root.join("src")).unwrap();
    fs::create_dir_all(base.join("config")).unwrap();
    fs::write(base.join("config/settings.toml"), AI).unwrap();
    let path = |n: usize| root.join(format!("src/part_{}.rs", n % FILES));
    for n in 0..FILES {
        let body = format!("/// Part {n}.\nfn part_{n}(x: u32) -> u32 {{\n    x + {n}\n}}\n");
        fs::write(path(n), body.repeat(20)).unwrap();
    }
    git(&root, &["init", "-q"]);
    git(&root, &["add", "."]);
    git(&root, &["commit", "-qm", "start"]);

    let mut options = IdeOptions::new(ConfigPaths::at(base.join("config")));
    options.server_overrides = vec![(
        LanguageId::new("rust"),
        Some(ServerConfig {
            id: "fake".into(),
            command: fake_server(),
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
            readiness: ServerReadiness::default(),
        }),
    )];
    let mut ide = Ide::new(options);
    ide.open_workspace(&root).unwrap();
    ide.set_workspace_trust(true).unwrap();
    ide.activate_ai_workbench(ActivationCause::ConversationTab)
        .unwrap();
    let run = ide_core::languages::provider::TaskAction::Run;
    let mut say = TaskConfig::custom("say", run, "git");
    // A program that ends at once on every system.
    say.extra_args = vec!["--version".into()];
    let task = ide.add_custom_task(say).unwrap();

    let started = Instant::now();
    let long = Duration::from_secs_f64(minutes * 60.0);
    let every = (long / 120).max(Duration::from_millis(500));
    let mut next = started;
    let mut rows: Vec<Held> = Vec::new();
    let mut log = std::env::var_os("SORITE_SOAK_LOG").map(|p| fs::File::create(p).unwrap());
    let mut talk = ide.conversation_start("start").unwrap();
    let mut round = 0usize;
    while started.elapsed() < long {
        let ids: Vec<_> = (0..OPEN)
            .map(|k| ide.open_file(&path(round * OPEN + k)).unwrap())
            .collect();
        for id in &ids {
            ide.edit(*id, EditCommand::Type(format!("// round {round}\n")));
            ide.request_hover(*id, 0).ok();
        }
        ide.poll(Instant::now());
        ide.undo(ids[0]);
        for id in &ids[1..] {
            ide.save(*id).unwrap();
        }
        ide.search_workspace(
            &SearchQuery {
                pattern: format!("part_{}", round % FILES),
                ..SearchQuery::default()
            },
            SearchLimits::default(),
        )
        .unwrap();
        wait(&mut ide, "the search", |ide| {
            matches!(ide.search_state(), SearchState::Done(_))
        });
        let run = ide.run_task(&task).unwrap();
        wait(&mut ide, "the task", |ide| {
            ide.task_run(run)
                .is_none_or(|r| matches!(r.state, RunState::Exited { .. }))
        });
        ide.vcs_refresh();
        ide.conversation_append(&talk, TurnKind::Answer, &format!("answer {round}"))
            .unwrap();
        ide.set_theme(["builtin.dark", "builtin.light"][round % 2])
            .unwrap();
        if round.is_multiple_of(10) {
            let terminal = ide.open_terminal(24, 80).unwrap();
            ide.poll(Instant::now());
            ide.close_terminal(terminal);
        }
        if round % 25 == 24 {
            ide.conversations_flush();
            ide.conversation_delete(&talk).unwrap();
            talk = ide.conversation_start("again").unwrap();
        }
        if round % 100 == 99 {
            ide.set_workspace_trust(false).unwrap();
            ide.set_workspace_trust(true).unwrap();
        }
        for id in ids {
            ide.close_document(id, true).unwrap();
        }
        // Every file was visited: back to the committed texts, so that
        // the project does not grow.
        if round * OPEN % FILES >= FILES - OPEN {
            git(&root, &["checkout", "-q", "--", "."]);
        }
        ide.poll(Instant::now());
        round += 1;
        if Instant::now() >= next {
            next += every;
            let now = held();
            let line = format!(
                "{:>8.1} s  round {round:>7}  {now:?}",
                started.elapsed().as_secs_f64()
            );
            eprintln!("{line}");
            if let Some(log) = &mut log {
                writeln!(log, "{line}").unwrap();
            }
            rows.push(now);
        }
    }

    // The start fills caches and is left out.
    let steady = &rows[rows.len() / 4..];
    let (early, late) = (&steady[..steady.len() / 3], &steady[steady.len() * 2 / 3..]);
    let grown = |of: fn(&Held) -> u64| (median(early, of), median(late, of));
    let anon = grown(|h| h.anon_kib);
    let pss = grown(|h| h.pss_kib);
    let files = grown(|h| h.files as u64);
    let threads = grown(|h| h.threads as u64);
    let children = grown(|h| h.children as u64);
    let said = format!(
        "{round} rounds in {minutes} min; median early, late: private {anon:?} KiB, \
         in all {pss:?} KiB, \
         open files {files:?}, threads {threads:?}, processes {children:?}"
    );
    eprintln!("{said}");
    if let Some(log) = &mut log {
        writeln!(log, "{said}").unwrap();
    }
    // A search or a poll may hold a few when the figures are taken.
    for (early, late) in [files, threads, children] {
        assert!(late <= early + 4, "{said}");
    }
    assert!(
        ide.service_statuses()
            .iter()
            .all(|s| !matches!(s.state, ServiceState::Failed { .. })),
        "the language server was given up"
    );
}

/// Measurement (P4H-009): what the process holds after a folder was
/// opened, indexed from nothing and closed, again and again. Set
/// `SORITE_INDEX_CORPUS` to the folder; run it with the allocator to
/// compare in `LD_PRELOAD`.
#[test]
#[ignore = "measurement on a corpus entry"]
fn measure_memory_after_indexing_and_closing() {
    let corpus = std::env::var_os("SORITE_INDEX_CORPUS").expect("SORITE_INDEX_CORPUS");
    let corpus = ide_core::workspace::canonicalize(Path::new(&corpus)).unwrap();
    let dir = tempfile::tempdir().unwrap();
    let empty = dir.path().join("empty");
    fs::create_dir_all(&empty).unwrap();
    let paths = ConfigPaths::at(dir.path().join("config"));
    let cache = paths.cache_base().join("index");
    let mut ide = Ide::new(IdeOptions::new(paths));
    ide.set_text_index(true).unwrap();
    let settled = |ide: &mut Ide, what: &str| {
        let row = held();
        println!(
            "{what}: PSS {} MiB, private {} MiB, {} threads, {} files",
            row.pss_kib / 1024,
            row.anon_kib / 1024,
            row.threads,
            row.files
        );
        ide.poll(Instant::now());
    };
    for round in 1..=6 {
        ide.open_workspace(&corpus).unwrap();
        wait(&mut ide, "indexing", |ide| {
            ide.indexing_idle() && ide.indexing_status().is_some_and(|s| s.indexed > 100)
        });
        settled(&mut ide, &format!("{round} indexed"));
        ide.open_workspace(&empty).unwrap();
        wait(&mut ide, "the empty folder", |ide| ide.indexing_idle());
        let until = Instant::now() + Duration::from_secs(5);
        while Instant::now() < until {
            ide.poll(Instant::now());
            std::thread::sleep(Duration::from_millis(20));
        }
        settled(&mut ide, &format!("{round} closed"));
        let _ = fs::remove_dir_all(&cache);
    }
}
