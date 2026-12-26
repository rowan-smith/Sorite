//! The workspace host (P4-039A, ADR 0117), an experiment in no product
//! build: the existing core where the files are, asked through
//! [`ide_remote::protocol`]. It has no window, no settings of a person, no
//! credentials and no AI provider, and it opens no port.
//!
//! One thread owns the [`Ide`]. Another reads what is asked and a third
//! writes what is said, so a slow connection holds neither.

use std::collections::BTreeMap;
use std::io::{BufReader, BufWriter, Read, Write};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, RecvTimeoutError, SyncSender, TrySendError, sync_channel};
use std::time::{Duration, Instant};

use ide_core::config::ConfigPaths;
use ide_core::credentials::{CredentialChoice, MemoryStore};
use ide_core::documents::{DocumentId, ExternalVersion, SaveError, Severity};
use ide_core::languages::provider::OutputStream;
use ide_core::replica::{ReplicaChange, ReplicaError, ReplicaLimits, ReplicaUpdate, SyncOutcome};
use ide_core::tasks::{RunId, RunState, TaskId};
use ide_core::text::{EditGroupHint, Revision};
use ide_core::workspace::NodeKind;
use ide_core::{Ide, IdeEvent, IdeOptions, OpenRequest, ProjectsState, SemanticStatus};

use ide_remote::protocol::{
    Answer, Call, Change, Entry, FromHost, Level, MAX_ASKED, MAX_DOCUMENTS, MAX_ENTRIES, MAX_LINE,
    MAX_OUTPUT, MAX_PROBLEMS, MAX_TASKS, MAX_TEXT, Problem, Refusal, RelPath, Task, ToHost,
    VERSION, cut, receive, send,
};

/// Messages waiting to be written. A connection that takes no more holds
/// the host, which then reads no more: nothing grows.
const WAITING: usize = 32;
/// Questions read ahead: all that the other side may have open, and their
/// cancellations, so the end of the connection is always seen.
const HEARD: usize = 4 * MAX_ASKED;
/// How long the last messages may take when the connection ends.
const LAST_WORDS: Duration = Duration::from_secs(2);
/// Longest a folder's timers wait when nothing happens.
const IDLE: Duration = Duration::from_millis(500);
/// How long a question for tasks stays open while tools are asked.
const LOOKING: Duration = Duration::from_secs(10);
/// How often a running task's output is passed on.
const OUTPUT_EVERY: Duration = Duration::from_millis(50);
/// Most output told of one task, in bytes. The task goes on.
const MAX_TASK_OUTPUT: u64 = 4 * 1024 * 1024;

enum Input {
    Asked(ToHost),
    /// The core has something new.
    Woken,
    /// The other side is gone, or is not understood.
    End,
}

struct Open {
    id: DocumentId,
    /// What the other side knows.
    revision: u64,
    problems: Option<(u64, usize, u64)>,
    server: String,
    /// The version found at the last refused save, and its name.
    over: Option<(u64, ExternalVersion)>,
}

enum Waiting {
    Read { path: PathBuf },
    List { path: PathBuf },
    Save { doc: u64 },
    Tasks { since: Instant },
}

struct Running {
    id: RunId,
    told: [u64; 2],
    looked: Instant,
    cut: bool,
}

struct Host {
    ide: Ide,
    out: SyncSender<FromHost>,
    /// The other side has ended.
    over: Arc<AtomicBool>,
    folder: Option<PathBuf>,
    documents: BTreeMap<u64, Open>,
    waiting: BTreeMap<u64, Waiting>,
    running: Option<Running>,
    next_over: u64,
}

/// The other side is gone.
struct Gone;

/// Serve one connection until its end. `config` is an empty folder of this
/// run alone: no settings and no trust of anybody are read.
pub fn serve(
    input: impl Read + Send + 'static,
    output: impl Write + Send + 'static,
    config: &Path,
) {
    serve_with(
        input,
        output,
        IdeOptions::new(ConfigPaths {
            dir: config.to_path_buf(),
        }),
    );
}

/// [`serve`] with other options of the core (tests bring a language server).
pub fn serve_with(
    input: impl Read + Send + 'static,
    output: impl Write + Send + 'static,
    mut options: IdeOptions,
) {
    let (heard, asked) = sync_channel::<Input>(HEARD);
    let (out, said) = sync_channel::<FromHost>(WAITING);
    let reader = heard.clone();
    let over = Arc::new(AtomicBool::new(false));
    let ended = over.clone();
    std::thread::spawn(move || {
        let mut input = BufReader::new(input);
        loop {
            let next = match receive::<ToHost>(&mut input) {
                Ok(Some(message)) => Input::Asked(message),
                Ok(None) => Input::End,
                Err(why) => {
                    eprintln!("the connection ends: {why}");
                    Input::End
                }
            };
            let end = matches!(next, Input::End);
            if end {
                ended.store(true, Ordering::Release);
            }
            if reader.send(next).is_err() || end {
                return;
            }
        }
    });
    let writer = std::thread::spawn(move || {
        let mut output = BufWriter::new(output);
        while let Ok(message) = said.recv() {
            if let Err(e) = send(&mut output, &message) {
                eprintln!("the connection ends: {e}");
                return;
            }
        }
    });
    options.waker = Box::new(move || {
        // Full means that it is about to look anyway.
        let _ = heard.try_send(Input::Woken);
    });
    options.credentials = CredentialChoice::Store(Arc::new(MemoryStore::default()));
    let mut host = Host {
        ide: Ide::new(options),
        out,
        over,
        folder: None,
        documents: BTreeMap::new(),
        waiting: BTreeMap::new(),
        running: None,
        next_over: 0,
    };
    let _ = host.run(&asked);
    // Every program started for the folder ends with the connection.
    host.ide.shutdown();
    drop(host);
    let until = Instant::now() + LAST_WORDS;
    while !writer.is_finished() && Instant::now() < until {
        std::thread::sleep(Duration::from_millis(5));
    }
}

impl Host {
    fn say(&self, message: FromHost) -> Result<(), Gone> {
        let mut message = message;
        loop {
            match self.out.try_send(message) {
                Ok(()) => return Ok(()),
                Err(TrySendError::Disconnected(_)) => return Err(Gone),
                // Nobody will ever take it.
                Err(TrySendError::Full(_)) if self.over.load(Ordering::Acquire) => {
                    return Err(Gone);
                }
                Err(TrySendError::Full(back)) => {
                    message = back;
                    std::thread::sleep(Duration::from_millis(5));
                }
            }
        }
    }

    fn answer(&self, id: u64, result: Result<Answer, Refusal>) -> Result<(), Gone> {
        self.say(match result {
            Ok(answer) => FromHost::Answer { id, answer },
            Err(why) => FromHost::Refused { id, why },
        })
    }

    fn run(&mut self, asked: &Receiver<Input>) -> Result<(), Gone> {
        self.say(FromHost::Hello {
            version: VERSION,
            build: env!("CARGO_PKG_VERSION").into(),
            system: format!("{} {}", std::env::consts::OS, std::env::consts::ARCH),
        })?;
        // The other side checks our version too and ends by itself.
        match asked.recv() {
            Ok(Input::Asked(ToHost::Hello { version: VERSION })) => {}
            _ => return Ok(()),
        }
        loop {
            let wait = match &self.running {
                Some(_) => OUTPUT_EVERY,
                None => IDLE,
            };
            match asked.recv_timeout(wait) {
                Ok(Input::Asked(ToHost::Ask { id, call })) => self.ask(id, call)?,
                Ok(Input::Asked(ToHost::Cancel { id })) => self.cancel(id)?,
                Ok(Input::Asked(ToHost::Hello { .. }) | Input::End)
                | Err(RecvTimeoutError::Disconnected) => return Ok(()),
                Ok(Input::Woken) | Err(RecvTimeoutError::Timeout) => {}
            }
            let events = self.ide.poll(Instant::now());
            self.events(events)?;
            self.finish_waiting()?;
            self.tell_documents()?;
            self.tell_task()?;
        }
    }

    // ---- what is asked -----------------------------------------------------

    fn ask(&mut self, id: u64, call: Call) -> Result<(), Gone> {
        if self.waiting.contains_key(&id) {
            return Err(Gone);
        }
        match self.act(id, call) {
            Ok(Some(answer)) => self.answer(id, Ok(answer)),
            // Answered when it is ready.
            Ok(None) => Ok(()),
            Err(why) => self.answer(id, Err(why)),
        }
    }

    fn act(&mut self, id: u64, call: Call) -> Result<Option<Answer>, Refusal> {
        if let Call::Open { folder, trusted } = call {
            return self.open(&folder, trusted).map(Some);
        }
        let Some(folder) = self.folder.clone() else {
            return Err(failed("no folder is open"));
        };
        match call {
            Call::Open { .. } => unreachable!("handled above"),
            Call::List { path } => {
                self.waiting.insert(
                    id,
                    Waiting::List {
                        path: below(&folder, &path),
                    },
                );
                Ok(None)
            }
            Call::Read { path } => {
                if self.documents.len() >= MAX_DOCUMENTS {
                    return Err(Refusal::Busy);
                }
                // A link is followed before the check, so it leads nowhere
                // the folder does not.
                let path = ide_core::workspace::canonicalize(&below(&folder, &path))
                    .map_err(|_| Refusal::NotFound)?;
                if !path.starts_with(&folder) {
                    return Err(Refusal::NotFound);
                }
                if std::fs::metadata(&path).is_ok_and(|m| m.len() > MAX_TEXT as u64) {
                    return Err(Refusal::TooLarge);
                }
                match self.ide.open_file_async(&path) {
                    Ok(OpenRequest::Existing(_) | OpenRequest::Started) => {}
                    Err(_) => return Err(Refusal::Busy),
                }
                self.waiting.insert(id, Waiting::Read { path });
                Ok(None)
            }
            Call::Text { doc } => self.text(doc).map(Some),
            Call::Edit { doc, base, changes } => self.edit(doc, base, changes).map(Some),
            Call::Save {
                doc,
                revision,
                over,
            } => {
                let open = self.documents.get_mut(&doc).ok_or(Refusal::NotFound)?;
                let now = self
                    .ide
                    .document(open.id)
                    .ok_or(Refusal::NotFound)?
                    .revision()
                    .0;
                if now != revision {
                    return Err(Refusal::Stale { revision: now });
                }
                if let Some(over) = over {
                    // Only the version the person was told of.
                    let Some((_, version)) = open.over.filter(|(name, _)| *name == over) else {
                        return Err(Refusal::Changed { over: None });
                    };
                    let saved = self.ide.overwrite(open.id, version);
                    return self.saved(doc, saved).map(Some);
                }
                self.ide.save_async(open.id).map_err(|_| Refusal::Busy)?;
                self.waiting.insert(id, Waiting::Save { doc });
                Ok(None)
            }
            Call::Reload { doc } => {
                let id = self.documents.get(&doc).ok_or(Refusal::NotFound)?.id;
                self.ide.reload(id).map_err(|e| failed(&e.to_string()))?;
                self.text(doc).map(Some)
            }
            Call::Close { doc } => {
                if let Some(open) = self.documents.remove(&doc) {
                    // The person's side decided about the text already.
                    let _ = self.ide.close_document(open.id, true);
                }
                Ok(Some(Answer::Done))
            }
            Call::Tasks => {
                self.trusted()?;
                let _ = self.ide.request_projects();
                let since = Instant::now();
                self.waiting.insert(id, Waiting::Tasks { since });
                Ok(None)
            }
            Call::Run { task } => {
                self.trusted()?;
                if self.running.is_some() {
                    return Err(Refusal::Busy);
                }
                let run = self.ide.run_task(&TaskId(task)).map_err(|e| failed(&e))?;
                self.running = Some(Running {
                    id: run,
                    told: [0; 2],
                    looked: Instant::now(),
                    cut: false,
                });
                Ok(Some(Answer::Done))
            }
            Call::Stop => {
                if let Some(running) = &self.running {
                    self.ide.cancel_task(running.id);
                }
                Ok(Some(Answer::Done))
            }
        }
    }

    fn open(&mut self, folder: &str, trusted: bool) -> Result<Answer, Refusal> {
        if self.folder.is_some() {
            return Err(failed("a folder is open already"));
        }
        let path = match folder.strip_prefix("~/") {
            Some(rest) => std::env::home_dir()
                .ok_or_else(|| failed("there is no home folder"))?
                .join(rest),
            None => PathBuf::from(folder),
        };
        if !path.is_absolute() {
            return Err(failed("the folder needs its whole path"));
        }
        self.ide
            .open_workspace(&path)
            .map_err(|e| failed(&e.to_string()))?;
        // The decision of the person, for this connection only: the folder
        // of settings goes with it.
        self.ide
            .set_workspace_trust(trusted)
            .map_err(|e| failed(&e))?;
        let root = self
            .ide
            .roots()
            .first()
            .map(|r| r.root().to_path_buf())
            .ok_or_else(|| failed("the folder did not open"))?;
        let shown = line(&root.display().to_string());
        self.folder = Some(root);
        Ok(Answer::Opened { folder: shown })
    }

    fn trusted(&self) -> Result<(), Refusal> {
        self.ide
            .authorize(ide_core::trust::Permission::WorkspaceExecution)
            .map(|_| ())
            .map_err(|_| Refusal::NotTrusted)
    }

    fn text(&mut self, doc: u64) -> Result<Answer, Refusal> {
        let open = self.documents.get_mut(&doc).ok_or(Refusal::NotFound)?;
        let (text, state) = self
            .ide
            .replica_snapshot(open.id)
            .ok_or(Refusal::NotFound)?;
        if text.len() > MAX_TEXT {
            return Err(Refusal::TooLarge);
        }
        open.revision = state.revision.0;
        Ok(Answer::Document {
            doc,
            revision: open.revision,
            text,
        })
    }

    fn edit(&mut self, doc: u64, base: u64, changes: Vec<Change>) -> Result<Answer, Refusal> {
        let open = self.documents.get_mut(&doc).ok_or(Refusal::NotFound)?;
        let added: usize = changes.iter().map(|c| c.insert.len()).sum();
        let now = self.ide.document(open.id).ok_or(Refusal::NotFound)?;
        if now.text.len_bytes().saturating_add(added) > 2 * MAX_TEXT {
            return Err(Refusal::TooLarge);
        }
        let updates = changes
            .into_iter()
            .map(|c| ReplicaUpdate {
                changes: vec![ReplicaChange {
                    from_utf16: c.from,
                    to_utf16: c.to,
                    insert: c.insert,
                }],
                hint: EditGroupHint::Standalone,
                seal_before: false,
                selection: None,
                secondary: None,
            })
            .collect();
        match self.ide.sync_replica(
            open.id,
            Revision(base),
            None,
            updates,
            ReplicaLimits::default(),
        ) {
            Ok(SyncOutcome::Applied(state)) => {
                open.revision = state.revision.0;
                Ok(Answer::Edited {
                    revision: open.revision,
                })
            }
            Ok(
                SyncOutcome::Behind { state, .. }
                | SyncOutcome::Resync(state)
                | SyncOutcome::Duplicate { state, .. },
            ) => Err(Refusal::Stale {
                revision: state.revision.0,
            }),
            Err(ReplicaError::TooLarge(_)) => Err(Refusal::TooLarge),
            Err(e) => Err(failed(&e.to_string())),
        }
    }

    /// The answer to a save, from what the core says of it.
    fn saved(&mut self, doc: u64, result: Result<(), SaveError>) -> Result<Answer, Refusal> {
        let open = self.documents.get_mut(&doc).ok_or(Refusal::NotFound)?;
        match result {
            Ok(()) => {
                open.over = None;
                open.revision = self
                    .ide
                    .document(open.id)
                    .ok_or(Refusal::NotFound)?
                    .revision()
                    .0;
                Ok(Answer::Saved {
                    revision: open.revision,
                })
            }
            Err(SaveError::Conflict { external, .. }) => {
                self.next_over += 1;
                open.over = external.map(|version| (self.next_over, version));
                Err(Refusal::Changed {
                    over: open.over.map(|(name, _)| name),
                })
            }
            Err(e) => Err(failed(&e.to_string())),
        }
    }

    fn cancel(&mut self, id: u64) -> Result<(), Gone> {
        // A save is not taken back: its answer says what became of it.
        match self.waiting.get(&id) {
            None | Some(Waiting::Save { .. }) => Ok(()),
            Some(_) => {
                if let Some(Waiting::Read { path }) = self.waiting.remove(&id) {
                    self.forget_unasked(&path);
                }
                self.answer(id, Err(Refusal::Cancelled))
            }
        }
    }

    /// Close what was read for a cancelled question, if nobody has it.
    fn forget_unasked(&mut self, path: &Path) {
        let found = self.ide.documents().find(|d| d.path == path).map(|d| d.id);
        if let Some(id) = found
            && !self.documents.values().any(|o| o.id == id)
        {
            let _ = self.ide.close_document(id, false);
        }
    }

    // ---- what happens by itself --------------------------------------------

    fn events(&mut self, events: Vec<IdeEvent>) -> Result<(), Gone> {
        for event in events {
            let (id, result) = match event {
                IdeEvent::Saved(id) => (id, Ok(())),
                IdeEvent::SaveFailed { id, error } => (id, Err(error)),
                // Nothing here is shown to anybody.
                _ => continue,
            };
            let asked: Vec<(u64, u64)> = self
                .waiting
                .iter()
                .filter_map(|(ask, w)| match w {
                    Waiting::Save { doc } if self.documents.get(doc)?.id == id => {
                        Some((*ask, *doc))
                    }
                    _ => None,
                })
                .collect();
            // Every save of the document that waited is this one.
            let mut result = Some(result);
            for (ask, doc) in asked {
                self.waiting.remove(&ask);
                let answer = match result.take() {
                    Some(result) => self.saved(doc, result),
                    None => Err(Refusal::Busy),
                };
                self.answer(ask, answer)?;
            }
        }
        Ok(())
    }

    fn finish_waiting(&mut self) -> Result<(), Gone> {
        let asked: Vec<u64> = self.waiting.keys().copied().collect();
        for ask in asked {
            let ready = match &self.waiting[&ask] {
                Waiting::Save { .. } => None,
                Waiting::Read { path } => {
                    let path = path.clone();
                    self.finish_read(&path)
                }
                Waiting::List { path } => {
                    let path = path.clone();
                    self.finish_list(&path)
                }
                Waiting::Tasks { since } => self.finish_tasks(*since),
            };
            if let Some(result) = ready {
                self.waiting.remove(&ask);
                self.answer(ask, result)?;
            }
        }
        Ok(())
    }

    fn finish_read(&mut self, path: &Path) -> Option<Result<Answer, Refusal>> {
        if self.ide.is_opening(path) {
            return None;
        }
        let Some(id) = self.ide.documents().find(|d| d.path == path).map(|d| d.id) else {
            return Some(Err(failed("it could not be read as text")));
        };
        let doc = id.as_u64();
        self.documents.entry(doc).or_insert(Open {
            id,
            revision: 0,
            problems: None,
            server: String::new(),
            over: None,
        });
        Some(self.text(doc))
    }

    fn finish_list(&mut self, path: &Path) -> Option<Result<Answer, Refusal>> {
        let root = self.ide.roots().first()?;
        let root_id = root.id();
        let Some(node) = root.tree.find(path) else {
            return Some(Err(Refusal::NotFound));
        };
        let n = root.tree.node(node);
        if n.kind != NodeKind::Directory {
            return Some(Err(Refusal::NotFound));
        }
        let Some(children) = &n.children else {
            if let Some(error) = &n.error {
                return Some(Err(failed(error)));
            }
            if !n.loading && self.ide.expand_root_directory(root_id, node).is_err() {
                return Some(Err(Refusal::Busy));
            }
            return None;
        };
        let mut more = n.omitted;
        let mut entries = Vec::new();
        for child in children {
            let child = root.tree.node(*child);
            // A name this protocol cannot say is counted, not renamed.
            let sayable = RelPath::parse(&child.name).is_ok_and(|p| p.parts().count() == 1)
                && child.name.len() <= MAX_LINE
                && !child.name.chars().any(char::is_control);
            if !sayable || entries.len() == MAX_ENTRIES {
                more += 1;
                continue;
            }
            entries.push(Entry {
                name: child.name.clone(),
                folder: child.kind == NodeKind::Directory,
            });
        }
        Some(Ok(Answer::Listed { entries, more }))
    }

    fn finish_tasks(&mut self, since: Instant) -> Option<Result<Answer, Refusal>> {
        match self.ide.projects() {
            // Build tools can take long. The other side hears that we live.
            ProjectsState::NotRequested | ProjectsState::Discovering => {
                return (since.elapsed() > LOOKING).then(|| {
                    Ok(Answer::Tasks {
                        tasks: Vec::new(),
                        looking: true,
                    })
                });
            }
            ProjectsState::Failed(why) => return Some(Err(failed(why))),
            ProjectsState::Ready(_) => {}
        }
        let tasks = (self.ide.task_configs().iter())
            // A terminal has no message here.
            .filter(|t| !t.terminal && t.id.0.len() <= MAX_LINE)
            .take(MAX_TASKS)
            .map(|t| Task {
                id: t.id.0.clone(),
                label: line(&t.label),
            })
            .collect();
        Some(Ok(Answer::Tasks {
            tasks,
            looking: false,
        }))
    }

    /// Text, problems and server of every open document, when they changed.
    fn tell_documents(&mut self) -> Result<(), Gone> {
        let mut said = Vec::new();
        for (doc, open) in &mut self.documents {
            let Some(document) = self.ide.document(open.id) else {
                continue;
            };
            let revision = document.revision().0;
            // An edit or a save that was asked for told of it already.
            if open.revision != revision {
                open.revision = revision;
                said.push(FromHost::Moved {
                    doc: *doc,
                    revision,
                });
            }
            let mark = {
                use std::hash::{Hash, Hasher};
                let mut h = std::hash::DefaultHasher::new();
                for d in &document.diagnostics {
                    (d.range.start, d.range.end, &d.message).hash(&mut h);
                }
                (revision, document.diagnostics.len(), h.finish())
            };
            if open.problems != Some(mark) {
                // Nothing to say is said once something was.
                let news = open.problems.is_some_and(|(_, n, _)| n > 0) || mark.1 > 0;
                open.problems = Some(mark);
                if news {
                    let items: Vec<Problem> = document
                        .diagnostics
                        .iter()
                        .take(MAX_PROBLEMS)
                        .map(|d| Problem {
                            from: document.text.char_to_utf16_offset(d.range.start),
                            to: document.text.char_to_utf16_offset(d.range.end),
                            level: match d.severity {
                                Severity::Error => Level::Error,
                                Severity::Warning => Level::Warning,
                                Severity::Information => Level::Information,
                                Severity::Hint => Level::Hint,
                            },
                            message: cut(&d.message, MAX_LINE).to_owned(),
                            source: d.source.as_deref().map(line),
                            code: d.code.as_deref().map(line),
                            faded: d.unnecessary,
                        })
                        .collect();
                    said.push(FromHost::Problems {
                        doc: *doc,
                        revision,
                        more: document.diagnostics.len() - items.len(),
                        items,
                    });
                }
            }
            let server = match self.ide.language_status(open.id).semantic {
                SemanticStatus::NoServer => "no language server".to_owned(),
                SemanticStatus::RestrictedWorkspace { server } => {
                    format!("{server}: the folder is not trusted")
                }
                SemanticStatus::Service { server, state, .. } => {
                    format!("{server}: {}", state.label())
                }
                SemanticStatus::DisabledByProfile { server }
                | SemanticStatus::LargeDocument { server } => format!("{server}: off"),
                SemanticStatus::OutsideWorkspace => "outside the folder".to_owned(),
            };
            if open.server != server {
                open.server.clone_from(&server);
                said.push(FromHost::Server {
                    doc: *doc,
                    text: line(&server),
                });
            }
        }
        said.into_iter().try_for_each(|m| self.say(m))
    }

    fn tell_task(&mut self) -> Result<(), Gone> {
        let Some(running) = &mut self.running else {
            return Ok(());
        };
        let view = self.ide.task_run(running.id);
        let ended = view.as_ref().is_none_or(|v| !v.state.is_active());
        if !ended && running.looked.elapsed() < OUTPUT_EVERY {
            return Ok(());
        }
        running.looked = Instant::now();
        let mut said = Vec::new();
        for (i, stream) in [OutputStream::Stdout, OutputStream::Stderr]
            .into_iter()
            .enumerate()
        {
            loop {
                if running.told[0] + running.told[1] >= MAX_TASK_OUTPUT {
                    if !running.cut {
                        running.cut = true;
                        said.push(FromHost::Output {
                            text: "\n[more output is not shown]\n".into(),
                        });
                    }
                    break;
                }
                let Some(chunk) =
                    self.ide
                        .task_output_since(running.id, stream, running.told[i], MAX_OUTPUT / 4)
                else {
                    break;
                };
                if chunk.text.is_empty() {
                    break;
                }
                running.told[i] = chunk.end;
                said.push(FromHost::Output {
                    text: cut(&chunk.text, MAX_OUTPUT).to_owned(),
                });
            }
        }
        if ended {
            let (success, how) = match view.map(|v| v.state) {
                Some(RunState::Exited {
                    success, status, ..
                }) => (success, status),
                Some(RunState::Cancelled) => (false, "stopped".into()),
                Some(RunState::Failed(why)) => (false, why),
                _ => (false, "it is not known how it ended".into()),
            };
            said.push(FromHost::Ended {
                success,
                how: line(&how),
            });
            self.running = None;
        }
        said.into_iter().try_for_each(|m| self.say(m))
    }
}

fn below(folder: &Path, path: &RelPath) -> PathBuf {
    path.parts()
        .fold(folder.to_path_buf(), |p, part| p.join(part))
}

fn failed(why: &str) -> Refusal {
    Refusal::Failed { text: line(why) }
}

/// One line to show: no control characters, not too long.
fn line(text: &str) -> String {
    let clean: String = text
        .chars()
        .map(|c| if c.is_control() { ' ' } else { c })
        .collect();
    cut(&clean, MAX_LINE).to_owned()
}
