//! A folder in another place, over a loopback: the host runs on this
//! machine, either as the real program or on streams of the test, so all
//! systems check the same protocol. WSL itself is checked by `wsl_real`.

use std::fs;
use std::io::{PipeReader, PipeWriter, Write, pipe};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, mpsc};
use std::time::{Duration, Instant};

use ide_core::config::ConfigPaths;
use ide_core::documents::DocumentId;
use ide_core::languages::LanguageId;
use ide_core::languages::lsp::{ServerConfig, ServerReadiness};
use ide_core::text::{EditCommand, Selection};
use ide_core::{Ide, IdeOptions};
use ide_remote::link::{Link, Program};
use ide_remote::protocol::{
    Answer, Call, Entry, FromHost, Refusal, RelPath, ToHost, VERSION, receive, send,
};
use ide_workbench::remote::{Choice, Folder, Happened, Place, Question, Remote, State};
use workspace_host as host;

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

fn rel(path: &str) -> RelPath {
    RelPath::parse(path).unwrap()
}

/// How a test reaches the host.
#[derive(Clone, Copy, PartialEq)]
enum By {
    /// The program that would run in WSL.
    Program,
    /// The same code on streams, with a language server of the test.
    Streams,
}

struct Case {
    dir: tempfile::TempDir,
    /// The folder "there".
    there: PathBuf,
    ide: Ide,
    remote: Remote,
    said: Vec<Happened>,
}

impl Case {
    fn new(by: By, trusted: bool) -> Self {
        let dir = tempfile::tempdir().unwrap();
        let there = ide_core::workspace::canonicalize(dir.path())
            .unwrap()
            .join("there");
        fs::create_dir_all(there.join("src")).unwrap();
        fs::write(there.join("src/main.rs"), "fn main() {}\n").unwrap();
        fs::write(there.join("notes.txt"), "one\ntwo\n").unwrap();
        let place = Place {
            name: "Loop".into(),
            folder: there.display().to_string(),
            trusted,
        };
        let wake: Arc<dyn Fn() + Send + Sync> = Arc::new(|| {});
        let remote = match by {
            By::Program => {
                let program = Program {
                    program: env!("CARGO_BIN_EXE_sorite-workspace-host").into(),
                    args: Vec::new(),
                };
                Remote::connect(place, program, wake)
            }
            By::Streams => {
                let runs = Arc::new(AtomicUsize::new(0));
                let base = dir.path().to_path_buf();
                let dial = move |wake| {
                    let n = runs.fetch_add(1, Ordering::Relaxed);
                    let options = with_server(&base.join(format!("config-{n}")));
                    let (from, to) = served(options);
                    Ok(Link::over(from, to, wake))
                };
                Remote::connect_with(place, Box::new(dial), wake)
            }
        };
        let ide = Ide::new(IdeOptions::new(ConfigPaths::at(dir.path().join("here"))));
        Self {
            dir,
            there,
            ide,
            remote,
            said: Vec::new(),
        }
    }

    fn ready(by: By, trusted: bool) -> Self {
        let mut case = Self::new(by, trusted);
        case.until("ready", |c| matches!(c.remote.state(), State::Ready { .. }));
        case
    }

    fn poll(&mut self) {
        self.ide.poll(Instant::now());
        let said = self.remote.poll(&mut self.ide, Instant::now());
        self.said.extend(said);
    }

    fn until(&mut self, what: &str, done: impl Fn(&mut Self) -> bool) {
        let deadline = Instant::now() + Duration::from_secs(60);
        loop {
            self.poll();
            if done(self) {
                return;
            }
            assert!(
                Instant::now() < deadline,
                "not {what}: {:?}, {:?}",
                self.remote.state(),
                self.said
            );
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    fn open(&mut self, path: &str) -> DocumentId {
        let path = rel(path);
        self.remote.open(&path).unwrap();
        self.until("opened", |c| {
            c.remote
                .documents()
                .any(|d| c.remote.about(d).unwrap().0 == &path)
        });
        self.remote
            .documents()
            .find(|d| self.remote.about(*d).unwrap().0 == &path)
            .unwrap()
    }

    fn type_at_start(&mut self, id: DocumentId, text: &str) {
        self.ide.set_selection(id, Selection::caret(0));
        self.ide.edit(id, EditCommand::Insert(text.into()));
    }

    fn text(&self, id: DocumentId) -> String {
        self.ide.document(id).unwrap().text.text()
    }

    fn dirty(&self, id: DocumentId) -> bool {
        self.ide.document(id).unwrap().text.is_dirty()
    }

    fn asked(&self, id: DocumentId) -> Option<Question> {
        self.remote.about(id).unwrap().2
    }

    fn save(&mut self, id: DocumentId) {
        self.said.clear();
        self.remote.save(id).unwrap();
        self.until("saved", |c| {
            let how = c.said.iter().find(|h| {
                matches!(
                    h,
                    Happened::Saved(d) | Happened::NotSaved(d, _) | Happened::Asked(d, _)
                    if *d == id
                )
            });
            how.is_some()
        });
    }

    fn there(&self, path: &str) -> String {
        fs::read_to_string(self.there.join(path)).unwrap()
    }

    fn lose(&mut self) {
        self.remote.link_for_test().unwrap().kill_for_test();
        self.until("lost", |c| matches!(c.remote.state(), State::Lost { .. }));
    }

    fn again(&mut self) {
        self.remote.reconnect();
        self.until("ready again", |c| {
            matches!(c.remote.state(), State::Ready { .. })
        });
    }
}

fn with_server(config: &Path) -> IdeOptions {
    let mut options = IdeOptions::new(ConfigPaths::at(config));
    options.server_overrides = vec![(
        LanguageId::new("rust"),
        Some(ServerConfig {
            id: "rust-analyzer".into(),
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
            readiness: ServerReadiness::Running,
        }),
    )];
    options
}

/// The host on a thread; what it says and what it hears.
fn served(options: IdeOptions) -> (PipeReader, PipeWriter) {
    let (from, said) = pipe().unwrap();
    let (heard, to) = pipe().unwrap();
    std::thread::spawn(move || host::serve_with(heard, said, options));
    (from, to)
}

// ---- the ordinary way ------------------------------------------------------

#[test]
fn a_file_is_edited_here_and_saved_there() {
    let mut c = Case::ready(By::Program, false);
    let root = rel("");
    c.until("listed", |c| {
        matches!(c.remote.folder(&root), Some(Folder::Read { .. }))
    });
    let Some(Folder::Read { entries, .. }) = c.remote.folder(&root) else {
        unreachable!()
    };
    let names: Vec<_> = entries
        .iter()
        .map(|e| (e.name.as_str(), e.folder))
        .collect();
    assert!(names.contains(&("src", true)) && names.contains(&("notes.txt", false)));

    let id = c.open("notes.txt");
    assert_eq!(c.text(id), "one\ntwo\n");
    assert!(!c.dirty(id));
    // Positions cross in UTF-16 units: letters of one, two and more bytes.
    c.type_at_start(id, "é😀 zero\n");
    c.type_at_start(id, "a\n");
    assert!(c.dirty(id));
    assert_eq!(c.there("notes.txt"), "one\ntwo\n", "nothing is saved yet");
    c.save(id);
    assert_eq!(c.said.last(), Some(&Happened::Saved(id)));
    assert_eq!(c.there("notes.txt"), "a\né😀 zero\none\ntwo\n");
    assert!(!c.dirty(id));

    // Typing after a save was asked for stays unsaved.
    c.type_at_start(id, "b\n");
    c.remote.save(id).unwrap();
    c.poll();
    c.type_at_start(id, "c\n");
    c.save(id);
    c.until("settled", |c| !c.dirty(id));
    assert_eq!(c.there("notes.txt"), c.text(id));
    // Undo is of this side and is sent like any edit.
    c.ide.undo(id);
    c.save(id);
    assert_eq!(c.there("notes.txt"), c.text(id));
}

#[test]
fn a_file_that_changed_there_is_never_overwritten_unasked() {
    let mut c = Case::ready(By::Program, false);
    let id = c.open("notes.txt");
    c.type_at_start(id, "mine\n");
    fs::write(c.there.join("notes.txt"), "theirs, longer\n").unwrap();
    c.save(id);
    let Some(Question::Changed { over: Some(_) }) = c.asked(id) else {
        panic!("{:?}", c.said)
    };
    assert_eq!(c.there("notes.txt"), "theirs, longer\n");
    assert_eq!(c.text(id), "mine\none\ntwo\n");
    assert!(c.remote.save(id).is_err(), "first the question");

    // It changes once more: "mine" is for the version that was seen.
    fs::write(c.there.join("notes.txt"), "theirs, once more\n").unwrap();
    c.said.clear();
    c.remote.choose(id, Choice::Mine).unwrap();
    c.until("asked again", |c| c.asked(id).is_some());
    assert_eq!(c.there("notes.txt"), "theirs, once more\n");
    c.remote.choose(id, Choice::Mine).unwrap();
    c.until("saved", |c| c.said.contains(&Happened::Saved(id)));
    assert_eq!(c.there("notes.txt"), "mine\none\ntwo\n");

    // The other answer.
    c.type_at_start(id, "more\n");
    fs::write(c.there.join("notes.txt"), "theirs at last\n").unwrap();
    c.save(id);
    c.remote.choose(id, Choice::Theirs).unwrap();
    c.until("taken", |c| c.text(id) == "theirs at last\n");
    assert!(!c.dirty(id));
    c.ide.undo(id);
    assert_eq!(c.text(id), "more\nmine\none\ntwo\n", "nothing is gone");
    c.save(id);
    assert_eq!(c.there("notes.txt"), "more\nmine\none\ntwo\n");
}

#[test]
fn an_unchanged_file_follows_what_happens_there() {
    let mut c = Case::ready(By::Program, false);
    let id = c.open("notes.txt");
    fs::write(c.there.join("notes.txt"), "changed there\n").unwrap();
    c.until("followed", |c| c.text(id) == "changed there\n");
    assert!(!c.dirty(id) && c.asked(id).is_none());
    c.type_at_start(id, "and here\n");
    c.save(id);
    assert_eq!(c.there("notes.txt"), "and here\nchanged there\n");
}

#[test]
fn rules_of_the_folder_that_change_a_saved_text_come_back() {
    let mut c = Case::new(By::Program, false);
    fs::write(
        c.there.join(".editorconfig"),
        "root = true\n[*]\ninsert_final_newline = true\ntrim_trailing_whitespace = true\n",
    )
    .unwrap();
    c.until("ready", |c| matches!(c.remote.state(), State::Ready { .. }));
    let id = c.open("notes.txt");
    c.type_at_start(id, "spaces   \n");
    c.save(id);
    let there = c.there("notes.txt");
    assert_eq!(there, "spaces\none\ntwo\n");
    c.until("the same", |c| c.text(id) == there && !c.dirty(id));
}

#[test]
fn a_closed_or_adopted_document_is_let_go() {
    let mut c = Case::ready(By::Program, false);
    let id = c.open("notes.txt");
    c.ide.close_document(id, true).unwrap();
    c.poll();
    assert!(!c.remote.holds(id));
    let id = c.open("notes.txt");
    c.type_at_start(id, "kept here\n");
    // Save As: from now on it is a file of this machine.
    let here = c.dir.path().join("copy.txt");
    c.ide.save_as(id, &here).unwrap();
    c.poll();
    assert!(!c.remote.holds(id));
    assert_eq!(fs::read_to_string(here).unwrap(), "kept here\none\ntwo\n");
    assert_eq!(c.there("notes.txt"), "one\ntwo\n");
}

// ---- programs --------------------------------------------------------------

#[test]
fn without_trust_nothing_of_the_folder_runs() {
    let mut c = Case::ready(By::Streams, false);
    let id = c.open("src/main.rs");
    c.until("told", |c| !c.remote.about(id).unwrap().1.is_empty());
    let server = c.remote.about(id).unwrap().1.to_owned();
    assert!(server.contains("not trusted"), "{server}");
    c.remote.find_tasks().unwrap();
    c.until("refused", |c| c.remote.tasks().is_some());
    assert_eq!(c.remote.tasks(), Some(&[][..]));
    assert!(
        c.said
            .iter()
            .any(|h| matches!(h, Happened::Notice(t) if t.contains("not trusted"))),
        "{:?}",
        c.said
    );
}

#[test]
fn a_language_server_there_judges_what_is_typed_here() {
    let mut c = Case::ready(By::Streams, true);
    let id = c.open("src/main.rs");
    c.until("running", |c| {
        c.remote.about(id).unwrap().1.contains("running")
    });
    // Not saved: the server there sees the text of here.
    c.type_at_start(id, "// é😀 ERROR\n");
    let marks = |c: &mut Case| -> Vec<(usize, usize)> {
        let doc = c.ide.document(id).unwrap();
        doc.diagnostics
            .iter()
            .map(|d| (d.range.start, d.range.end))
            .collect()
    };
    c.until("a problem", |c| marks(c) == [(6, 11)]);
    // The next letter clears it, and the new answer has the new place.
    c.type_at_start(id, "//\n");
    c.until("moved", |c| marks(c) == [(9, 14)]);
    assert_eq!(c.there("src/main.rs"), "fn main() {}\n");
    // Nothing of it ran on this side.
    assert!(c.ide.roots().is_empty());
}

#[test]
fn a_task_runs_there_and_can_be_stopped() {
    let mut c = Case::new(By::Program, true);
    fs::write(
        c.there.join("Cargo.toml"),
        "[package]\nname = \"loopback\"\nversion = \"0.1.0\"\nedition = \"2021\"\n[workspace]\n",
    )
    .unwrap();
    fs::write(
        c.there.join("src/main.rs"),
        "fn main() { println!(\"said there\"); }\n",
    )
    .unwrap();
    c.until("ready", |c| matches!(c.remote.state(), State::Ready { .. }));
    c.remote.find_tasks().unwrap();
    c.until("tasks", |c| c.remote.tasks().is_some());
    let tasks = c.remote.tasks().unwrap().to_vec();
    let Some(run) = tasks
        .iter()
        .find(|t| t.label.to_lowercase().contains("run") && !t.label.contains("release"))
    else {
        panic!("{tasks:?} {:?}", c.said)
    };
    c.remote.start_task(run).unwrap();
    assert!(c.remote.start_task(run).is_err(), "one at a time");
    c.until("ended", |c| c.remote.run().unwrap().ended.is_some());
    let view = c.remote.run().unwrap();
    assert!(view.ended.as_ref().unwrap().0, "{view:?}");
    assert!(view.output.contains("said there"), "{view:?}");

    fs::write(
        c.there.join("src/main.rs"),
        "fn main() { println!(\"waits\"); loop { std::thread::sleep(std::time::Duration::from_secs(1)); } }\n",
    )
    .unwrap();
    c.remote.start_task(run).unwrap();
    c.until("waiting", |c| {
        c.remote.run().unwrap().output.contains("waits")
    });
    c.remote.stop_task().unwrap();
    c.until("stopped", |c| c.remote.run().unwrap().ended.is_some());
    assert!(!c.remote.run().unwrap().ended.as_ref().unwrap().0);
}

// ---- lost connections ------------------------------------------------------

#[test]
fn a_lost_connection_loses_no_text() {
    let mut c = Case::ready(By::Program, false);
    let notes = c.open("notes.txt");
    let main = c.open("src/main.rs");
    c.type_at_start(notes, "before\n");
    c.poll();
    c.lose();
    // Everything goes on here, and saving says that it cannot.
    c.type_at_start(notes, "after\n");
    assert!(c.remote.save(notes).unwrap_err().contains("kept here"));
    assert_eq!(c.there("notes.txt"), "one\ntwo\n");
    // The other file changes there meanwhile, and here it did not.
    fs::write(c.there.join("src/main.rs"), "fn other() {}\n").unwrap();
    c.again();
    c.until("compared", |c| c.text(main) == "fn other() {}\n");
    assert_eq!(c.text(notes), "after\nbefore\none\ntwo\n");
    assert!(c.dirty(notes) && c.asked(notes).is_none());
    c.save(notes);
    assert_eq!(c.there("notes.txt"), "after\nbefore\none\ntwo\n");
}

#[test]
fn after_a_lost_connection_two_changed_texts_ask() {
    let mut c = Case::ready(By::Program, false);
    let notes = c.open("notes.txt");
    let main = c.open("src/main.rs");
    c.type_at_start(notes, "mine\n");
    c.type_at_start(main, "// mine\n");
    c.lose();
    fs::write(c.there.join("notes.txt"), "theirs\n").unwrap();
    fs::remove_file(c.there.join("src/main.rs")).unwrap();
    c.again();
    c.until("asked", |c| {
        c.asked(notes).is_some() && c.asked(main).is_some()
    });
    assert_eq!(c.asked(notes), Some(Question::Moved));
    assert_eq!(c.asked(main), Some(Question::Gone));
    assert_eq!(c.text(notes), "mine\none\ntwo\n");
    assert_eq!(c.text(main), "// mine\nfn main() {}\n");
    assert!(c.remote.save(main).unwrap_err().contains("Save As"));
    c.remote.choose(notes, Choice::Mine).unwrap();
    c.said.clear();
    c.until("free", |c| c.remote.save(notes).is_ok());
    c.until("saved", |c| c.said.contains(&Happened::Saved(notes)));
    assert_eq!(c.there("notes.txt"), "mine\none\ntwo\n");
}

// ---- other hosts -----------------------------------------------------------

/// A host written by the test: every connection runs `act`.
fn scripted(
    act: impl Fn(PipeReader, PipeWriter) + Clone + Send + 'static,
) -> (Ide, Remote, tempfile::TempDir) {
    let dial = move |wake| {
        let (from, said) = pipe().unwrap();
        let (heard, to) = pipe().unwrap();
        let act = act.clone();
        std::thread::spawn(move || act(heard, said));
        Ok(Link::over(from, to, wake))
    };
    let place = Place {
        name: "Bad".into(),
        folder: "/there".into(),
        trusted: false,
    };
    let dir = tempfile::tempdir().unwrap();
    let ide = Ide::new(IdeOptions::new(ConfigPaths::at(dir.path())));
    let remote = Remote::connect_with(place, Box::new(dial), Arc::new(|| {}));
    (ide, remote, dir)
}

fn why_lost(ide: &mut Ide, remote: &mut Remote) -> String {
    why_lost_at(ide, remote, Instant::now)
}

fn why_lost_at(ide: &mut Ide, remote: &mut Remote, now: impl Fn() -> Instant) -> String {
    let deadline = Instant::now() + Duration::from_secs(30);
    loop {
        remote.poll(ide, now());
        if let State::Lost { why } = remote.state() {
            return why.clone();
        }
        assert!(Instant::now() < deadline, "{:?}", remote.state());
        std::thread::sleep(Duration::from_millis(2));
    }
}

fn hello(out: &mut PipeWriter) {
    let message = FromHost::Hello {
        version: VERSION,
        build: "0".into(),
        system: "test".into(),
    };
    send(out, &message).unwrap();
}

/// Greet, open the folder, then answer the next question with `answer`.
fn answers(
    answer: impl Fn(u64) -> FromHost + Clone + Send + 'static,
) -> (Ide, Remote, tempfile::TempDir) {
    scripted(move |heard, mut said| {
        hello(&mut said);
        let mut heard = std::io::BufReader::new(heard);
        let mut first = true;
        while let Ok(Some(message)) = receive::<ToHost>(&mut heard) {
            let ToHost::Ask { id, .. } = message else {
                continue;
            };
            let message = match std::mem::take(&mut first) {
                true => FromHost::Answer {
                    id,
                    answer: Answer::Opened {
                        folder: "/there".into(),
                    },
                },
                false => answer(id),
            };
            if send(&mut said, &message).is_err() {
                return;
            }
        }
    })
}

#[test]
fn another_version_is_refused_with_both_numbers() {
    let (mut ide, mut remote, _dir) = scripted(|_heard, mut said| {
        let message = FromHost::Hello {
            version: VERSION + 1,
            build: "9".into(),
            system: "test".into(),
        };
        let _ = send(&mut said, &message);
    });
    let why = why_lost(&mut ide, &mut remote);
    assert!(why.contains(&format!("version {}", VERSION + 1)), "{why}");
    assert!(why.contains("same build"), "{why}");

    // The host refuses the other way round, and does nothing for it.
    let dir = tempfile::tempdir().unwrap();
    let (from, mut to) = served(IdeOptions::new(ConfigPaths::at(dir.path())));
    let mut from = std::io::BufReader::new(from);
    assert!(matches!(
        receive::<FromHost>(&mut from),
        Ok(Some(FromHost::Hello { .. }))
    ));
    let hello = ToHost::Hello {
        version: VERSION + 1,
    };
    send(&mut to, &hello).unwrap();
    assert_eq!(receive::<FromHost>(&mut from), Ok(None));
}

#[test]
fn what_is_not_a_message_ends_the_connection() {
    let frame = |body: &str| format!("Content-Length: {}\r\n\r\n{body}", body.len());
    let deep = format!("{}{}", "[".repeat(10_000), "]".repeat(10_000));
    let cases: Vec<(&str, String)> = vec![
        ("a program that prints", "Welcome to Ubuntu\n\n".into()),
        ("too long", "Content-Length: 99999999999\r\n\r\n".into()),
        ("too deep", frame(&deep)),
        ("not known", frame(r#"{"t":"run_here","command":"x"}"#)),
        (
            "an unknown field",
            frame(r#"{"t":"moved","doc":1,"revision":1,"path":"/etc"}"#),
        ),
        (
            "an escape code",
            frame("{\"t\":\"server\",\"doc\":1,\"text\":\"\\u001b[2J\"}"),
        ),
        ("cut short", "Content-Length: 50\r\n\r\n{\"t\"".into()),
    ];
    for (what, bytes) in cases {
        let (mut ide, mut remote, _dir) = scripted(move |_heard, mut said| {
            hello(&mut said);
            let _ = said.write_all(bytes.as_bytes());
        });
        let why = why_lost(&mut ide, &mut remote);
        assert!(!why.contains('\u{1b}'), "{what}: {why}");
        assert_eq!(remote.documents().count(), 0, "{what}");
    }
}

#[test]
fn an_answer_to_nothing_or_to_something_else_ends_the_connection() {
    let answer = |id| FromHost::Answer {
        id,
        answer: Answer::Done,
    };
    for shift in [0, 1000] {
        let (mut ide, mut remote, _dir) = answers(move |id| answer(id + shift));
        while !matches!(remote.state(), State::Ready { .. }) {
            remote.poll(&mut ide, Instant::now());
        }
        remote.open(&rel("a.txt")).unwrap();
        why_lost(&mut ide, &mut remote);
        assert_eq!(ide.documents().count(), 0);
    }
}

#[test]
fn a_name_that_leads_elsewhere_ends_the_connection() {
    for name in ["..", "a/b", "/etc", "", "a\nb"] {
        let (mut ide, mut remote, _dir) = answers(move |id| FromHost::Answer {
            id,
            answer: Answer::Listed {
                entries: vec![Entry {
                    name: name.into(),
                    folder: true,
                }],
                more: 0,
            },
        });
        while !matches!(remote.state(), State::Ready { .. }) {
            remote.poll(&mut ide, Instant::now());
        }
        remote.list(rel(""));
        why_lost(&mut ide, &mut remote);
    }
}

#[test]
fn a_host_that_floods_is_cut_off() {
    let (mut ide, mut remote, _dir) = scripted(|_heard, mut said| {
        hello(&mut said);
        let text = "x".repeat(100);
        while send(&mut said, &FromHost::Output { text: text.clone() }).is_ok() {}
    });
    // At one instant: a slow reader makes the host wait instead, which
    // keeps it below the limit however long this takes.
    let now = Instant::now();
    let why = why_lost_at(&mut ide, &mut remote, || now);
    assert!(why.contains("too much"), "{why}");
}

#[test]
fn a_silent_host_is_given_up() {
    // Before it greets, and after.
    for greets in [false, true] {
        let (stay, held) = mpsc::channel::<()>();
        let held = Arc::new(std::sync::Mutex::new(held));
        let (mut ide, mut remote, _dir) = scripted(move |_heard, mut said| {
            if greets {
                hello(&mut said);
            }
            let _ = held.lock().unwrap().recv();
        });
        remote.patience = Duration::from_millis(200);
        let why = why_lost(&mut ide, &mut remote);
        assert!(why.contains("does not answer"), "{why}");
        drop(stay);
    }
}

#[test]
fn a_host_cannot_change_a_text_that_was_edited_here() {
    // It says that the text moved, again and again, with another one ready.
    let (mut ide, mut remote, _dir) = answers(|id| FromHost::Answer {
        id,
        answer: Answer::Document {
            doc: 1,
            revision: id,
            text: format!("from there {id}\n"),
        },
    });
    let poll = |ide: &mut Ide, remote: &mut Remote, done: &dyn Fn(&Ide, &Remote) -> bool| {
        let deadline = Instant::now() + Duration::from_secs(30);
        while !done(ide, remote) {
            assert!(Instant::now() < deadline);
            remote.poll(ide, Instant::now());
            std::thread::sleep(Duration::from_millis(1));
        }
    };
    poll(&mut ide, &mut remote, &|_, r| {
        matches!(r.state(), State::Ready { .. })
    });
    remote.open(&rel("a.txt")).unwrap();
    poll(&mut ide, &mut remote, &|_, r| r.documents().count() == 1);
    let id = remote.documents().next().unwrap();
    ide.edit(id, EditCommand::Insert("mine ".into()));
    let text = ide.document(id).unwrap().text.text();
    // The edit is answered with a document: not what was asked.
    poll(&mut ide, &mut remote, &|_, r| {
        matches!(r.state(), State::Lost { .. })
    });
    assert_eq!(ide.document(id).unwrap().text.text(), text);
    assert!(ide.document(id).unwrap().text.is_dirty());
}

// ---- the host against its other side ---------------------------------------

/// A client written by the test.
struct Raw {
    from: std::io::BufReader<PipeReader>,
    to: PipeWriter,
    next: u64,
    _dir: tempfile::TempDir,
    folder: PathBuf,
}

impl Raw {
    fn new(trusted: bool) -> Self {
        let dir = tempfile::tempdir().unwrap();
        let folder = ide_core::workspace::canonicalize(dir.path())
            .unwrap()
            .join("there");
        fs::create_dir_all(&folder).unwrap();
        fs::write(folder.join("a.txt"), "one\n").unwrap();
        fs::write(dir.path().join("secret.txt"), "not yours\n").unwrap();
        let (from, to) = served(IdeOptions::new(ConfigPaths::at(dir.path().join("config"))));
        let mut raw = Self {
            from: std::io::BufReader::new(from),
            to,
            next: 0,
            _dir: dir,
            folder,
        };
        assert!(matches!(raw.hear(), Some(FromHost::Hello { .. })));
        send(&mut raw.to, &ToHost::Hello { version: VERSION }).unwrap();
        let folder = raw.folder.display().to_string();
        let opened = raw.ask(Call::Open { folder, trusted });
        assert!(matches!(opened, Ok(Answer::Opened { .. })), "{opened:?}");
        raw
    }

    fn hear(&mut self) -> Option<FromHost> {
        receive(&mut self.from).unwrap()
    }

    fn say(&mut self, call: Call) -> u64 {
        self.next += 1;
        let id = self.next;
        send(&mut self.to, &ToHost::Ask { id, call }).unwrap();
        id
    }

    fn result(&mut self, of: u64) -> Result<Answer, Refusal> {
        loop {
            match self.hear().expect("the host ended") {
                FromHost::Answer { id, answer } if id == of => return Ok(answer),
                FromHost::Refused { id, why } if id == of => return Err(why),
                _ => {}
            }
        }
    }

    fn ask(&mut self, call: Call) -> Result<Answer, Refusal> {
        let id = self.say(call);
        self.result(id)
    }
}

#[test]
fn the_host_refuses_what_is_not_the_text_it_has() {
    let mut raw = Raw::new(false);
    let Ok(Answer::Document { doc, revision, .. }) = raw.ask(Call::Read { path: rel("a.txt") })
    else {
        panic!()
    };
    let change = |from, to| ide_remote::protocol::Change {
        from,
        to,
        insert: "x".into(),
    };
    let edit = |base, change| Call::Edit {
        doc,
        base,
        changes: vec![change],
    };
    assert!(matches!(
        raw.ask(edit(revision + 7, change(0, 0))),
        Err(Refusal::Stale { .. } | Refusal::Failed { .. })
    ));
    assert!(raw.ask(edit(revision, change(0, 900))).is_err());
    let Ok(Answer::Edited { revision: next }) = raw.ask(edit(revision, change(0, 0))) else {
        panic!()
    };
    let save = |revision, over| Call::Save {
        doc,
        revision,
        over,
    };
    assert_eq!(
        raw.ask(save(revision, None)),
        Err(Refusal::Stale { revision: next })
    );
    // A version nobody was told of cannot be named.
    assert_eq!(
        raw.ask(save(next, Some(1))),
        Err(Refusal::Changed { over: None })
    );
    assert_eq!(
        fs::read_to_string(raw.folder.join("a.txt")).unwrap(),
        "one\n"
    );
    assert_eq!(raw.ask(Call::Text { doc: 999 }), Err(Refusal::NotFound));
    let again = raw.ask(Call::Open {
        folder: "/".into(),
        trusted: true,
    });
    assert!(again.is_err(), "one folder for each connection");
    for call in [
        Call::Tasks,
        Call::Run {
            task: "cargo run".into(),
        },
    ] {
        assert_eq!(raw.ask(call), Err(Refusal::NotTrusted));
    }
}

#[cfg(unix)]
#[test]
fn a_link_out_of_the_folder_is_not_followed() {
    let mut raw = Raw::new(false);
    std::os::unix::fs::symlink("../secret.txt", raw.folder.join("way-out")).unwrap();
    let path = rel("way-out");
    assert_eq!(raw.ask(Call::Read { path }), Err(Refusal::NotFound));
}

#[test]
fn a_cancelled_question_is_answered_once() {
    let mut raw = Raw::new(false);
    let id = raw.say(Call::Read { path: rel("a.txt") });
    send(&mut raw.to, &ToHost::Cancel { id }).unwrap();
    // It may have been ready before; either way there is one answer.
    assert!(matches!(
        raw.result(id),
        Ok(Answer::Document { .. }) | Err(Refusal::Cancelled)
    ));
    let next = raw.say(Call::List { path: rel("") });
    loop {
        match raw.hear().unwrap() {
            FromHost::Answer { id: a, .. } if a == next => break,
            FromHost::Answer { id: a, .. } | FromHost::Refused { id: a, .. } => {
                panic!("a second answer to {a}")
            }
            _ => {}
        }
    }
}

#[test]
fn the_host_ends_with_its_connection() {
    let dir = tempfile::tempdir().unwrap();
    let mut child = Command::new(env!("CARGO_BIN_EXE_sorite-workspace-host"))
        .current_dir(dir.path())
        .stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::piped())
        .spawn()
        .unwrap();
    drop(child.stdin.take());
    let deadline = Instant::now() + Duration::from_secs(20);
    let status = loop {
        if let Some(status) = child.try_wait().unwrap() {
            break status;
        }
        assert!(Instant::now() < deadline);
        std::thread::sleep(Duration::from_millis(10));
    };
    assert!(status.success());
}
