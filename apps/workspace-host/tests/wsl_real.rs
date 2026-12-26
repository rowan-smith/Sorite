//! The WSL experiment with a real distribution, a real task and a real
//! language server (P4-039A). Opt-in: on Windows `SORITE_TEST_WSL` names a
//! distribution that has the host at [`ide_remote::wsl::HOST`], Rust with
//! rust-analyzer, and the project of [`FOLDER`] (the CI job
//! `wsl-experiment` prepares all of it). On Linux the same steps run
//! against the same program in an environment as empty as WSL gives it.

use std::path::PathBuf;
use std::process::Command;
use std::sync::Arc;
use std::time::{Duration, Instant};

use ide_core::config::ConfigPaths;
use ide_core::documents::Severity;
use ide_core::text::{EditCommand, Selection};
use ide_core::{Ide, IdeOptions};
use ide_remote::link::Program;
use ide_remote::protocol::RelPath;
use ide_remote::wsl;
use ide_workbench::remote::{Happened, Place, Remote, State};

const FOLDER: &str = "~/sorite-wsl-test";

/// A program run in the place, beside Sorite.
fn there(program: &str, args: &[&str]) -> String {
    let mut command = if cfg!(windows) {
        let name = std::env::var("SORITE_TEST_WSL").unwrap();
        let mut c = Command::new("wsl.exe");
        c.args(["--distribution", &name, "--cd", "~", "--exec", program]);
        c
    } else {
        let mut c = Command::new(program);
        c.current_dir(std::env::home_dir().unwrap());
        c
    };
    let out = command.args(args).output().unwrap();
    assert!(out.status.success(), "{out:?}");
    String::from_utf8(out.stdout).unwrap()
}

fn place() -> (Place, Program) {
    let (name, program) = if cfg!(windows) {
        let name = std::env::var("SORITE_TEST_WSL").expect("SORITE_TEST_WSL names a distribution");
        let found = wsl::distributions().unwrap();
        assert!(found.contains(&name), "{found:?}");
        let program = wsl::program(&name).unwrap();
        (name, program)
    } else {
        let host = PathBuf::from(env!("CARGO_BIN_EXE_sorite-workspace-host"));
        let home = std::env::home_dir().unwrap();
        // What `wsl.exe --exec` starts a program with: no profile was read.
        let args = [
            "-i".into(),
            format!("HOME={}", home.display()).into(),
            "PATH=/usr/local/bin:/usr/bin:/bin".into(),
            host.into_os_string(),
        ];
        let program = Program {
            program: "/usr/bin/env".into(),
            args: args.to_vec(),
        };
        ("here".into(), program)
    };
    let place = Place {
        name,
        folder: FOLDER.into(),
        trusted: true,
    };
    (place, program)
}

struct Case {
    ide: Ide,
    remote: Remote,
    said: Vec<Happened>,
}

impl Case {
    fn until(&mut self, what: &str, done: impl Fn(&mut Self) -> bool) {
        let start = Instant::now();
        loop {
            self.ide.poll(Instant::now());
            let said = self.remote.poll(&mut self.ide, Instant::now());
            self.said.extend(said);
            if done(self) {
                println!("EVIDENCE {what}: {} ms", start.elapsed().as_millis());
                return;
            }
            let state = self.remote.state();
            assert!(
                start.elapsed() < Duration::from_secs(300),
                "not {what}: {state:?}, {:?}, {:?}",
                self.said,
                self.remote.run()
            );
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    fn ready(&mut self, what: &str) {
        self.until(what, |c| matches!(c.remote.state(), State::Ready { .. }));
    }
}

#[test]
#[ignore = "needs a prepared WSL distribution on Windows, or ~/sorite-wsl-test on Linux"]
fn a_folder_in_a_real_distribution() {
    let (place, program) = place();
    let dir = tempfile::tempdir().unwrap();
    let mut c = Case {
        ide: Ide::new(IdeOptions::new(ConfigPaths::at(dir.path()))),
        remote: Remote::connect(place, program, Arc::new(|| {})),
        said: Vec::new(),
    };
    c.ready("connected");
    println!("EVIDENCE {:?}", c.remote.state());

    // One real task. What it prints names the system it ran on.
    c.remote.find_tasks().unwrap();
    c.until("tasks found", |c| c.remote.tasks().is_some());
    let tasks = c.remote.tasks().unwrap().to_vec();
    let run = tasks
        .iter()
        .find(|t| t.label.to_lowercase().contains("run") && !t.label.contains("release"))
        .unwrap_or_else(|| panic!("{tasks:?} {:?}", c.said));
    c.remote.start_task(run).unwrap();
    c.until("task ended", |c| c.remote.run().unwrap().ended.is_some());
    let view = c.remote.run().unwrap();
    assert!(view.ended.as_ref().unwrap().0, "{view:?}");
    assert!(view.output.contains("said on linux"), "{view:?}");

    // One real language server, on text that is only here.
    let path = RelPath::parse("src/main.rs").unwrap();
    c.remote.open(&path).unwrap();
    c.until("opened", |c| c.remote.documents().count() == 1);
    let id = c.remote.documents().next().unwrap();
    c.ide.set_selection(id, Selection::caret(0));
    let line = "const WRONG: u32 = \"é😀\";\n";
    c.ide.edit(id, EditCommand::Insert(line.into()));
    let errors = |c: &Case| -> Vec<String> {
        let document = c.ide.document(id).unwrap();
        let errors = document
            .diagnostics
            .iter()
            .filter(|d| d.severity == Severity::Error);
        errors.map(|d| d.message.clone()).collect()
    };
    c.until("a problem from the language server", |c| {
        !errors(c).is_empty()
    });
    println!("EVIDENCE {:?} {:?}", errors(&c), c.remote.about(id));
    let file = "sorite-wsl-test/src/main.rs";
    assert!(!there("cat", &[file]).contains("WRONG"), "not saved yet");
    c.ide.undo(id);
    c.until("no problem", |c| errors(c).is_empty());

    // The connection breaks: the whole distribution stops, or its host.
    c.ide
        .edit(id, EditCommand::Insert("// typed here\n".into()));
    if cfg!(windows) {
        let name = std::env::var("SORITE_TEST_WSL").unwrap();
        let mut stop = Command::new("wsl.exe");
        assert!(
            stop.args(["--terminate", &name])
                .status()
                .unwrap()
                .success()
        );
    } else {
        c.remote.link_for_test().unwrap().kill_for_test();
    }
    c.until("lost", |c| matches!(c.remote.state(), State::Lost { .. }));
    println!("EVIDENCE {:?}", c.remote.state());
    assert!(c.remote.save(id).is_err());
    c.remote.reconnect();
    c.ready("connected again");
    c.until("saved", |c| {
        let _ = c.remote.save(id);
        c.said.contains(&Happened::Saved(id))
    });
    let saved = there("cat", &[file]);
    assert_eq!(saved, c.ide.document(id).unwrap().text.text());
    assert!(saved.starts_with("// typed here\n"));
}
