//! The person's side of a folder in another place (P4-039A, ADR 0117).
//! **Experimental, in no product build** (feature `remote-experiment`).
//!
//! The documents being edited are documents of the local core. Typing, undo
//! and what is not saved never ask the other place. [`Remote::poll`] sends
//! the edits after the fact, against the revision they were made to, and
//! brings back what the host found. Nothing the host says replaces text the
//! person changed: then there is a [`Question`].

use std::collections::{BTreeMap, HashMap};
use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, Instant};

use ide_core::Ide;
use ide_core::documents::{DocumentDiagnostic, DocumentId, Severity};
use ide_core::replica::utf16_digest;
use ide_core::text::{Revision, SaveMarker};

use ide_remote::link::{self, Arrived, Dial, Link, Program};
use ide_remote::protocol::{
    Answer, Call, Change, Entry, FromHost, Level, MAX_ASKED, MAX_CHANGES, MAX_DOCUMENTS, MAX_TEXT,
    Problem, Refusal, RelPath, Task, ToHost, VERSION,
};

/// Output kept of the last task, in bytes: the newest.
const MAX_OUTPUT_KEPT: usize = 256 * 1024;
/// Messages taken in one poll, so that a busy host does not hold a frame.
const AT_ONCE: usize = 64;

/// A folder in another place, chosen by the person in Sorite's window. A
/// file of a folder can never name one.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Place {
    /// For the person, and the first part of a document's name.
    pub name: String,
    pub folder: String,
    /// What the person decided for this folder in this place. It holds for
    /// this connection and those that follow it, and is not stored.
    pub trusted: bool,
}

type Wake = Arc<dyn Fn() + Send + Sync>;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum State {
    Connecting,
    /// The folder's real path and the system, as the host tells them.
    Ready {
        folder: String,
        system: String,
    },
    Lost {
        why: String,
    },
}

/// Two texts, and the person has to choose.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Question {
    /// The file changed there before what was typed here arrived.
    Moved,
    /// The file changed there before it was saved.
    Changed { over: Option<u64> },
    /// The file is no longer there. The text is only here now.
    Gone,
}

/// The answer to a [`Question`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Choice {
    /// Keep the text here. After [`Question::Changed`] it is saved over
    /// exactly the version that was found.
    Mine,
    /// Take the text there. What is here can be brought back with Undo.
    Theirs,
}

/// Something the window shows.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Happened {
    Opened(DocumentId),
    Saved(DocumentId),
    NotSaved(DocumentId, String),
    Asked(DocumentId, Question),
    Notice(String),
    Lost(String),
}

/// What is known of a folder's content.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Folder {
    Reading,
    Read { entries: Vec<Entry>, more: usize },
    Failed(String),
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Run {
    pub task: String,
    pub output: String,
    /// `None` while it runs.
    pub ended: Option<(bool, String)>,
}

/// A document as the host has it.
#[derive(Debug, Clone, Copy)]
struct There {
    doc: u64,
    revision: u64,
    /// UTF-16 units of the text there.
    length: usize,
}

#[derive(Debug, Default)]
enum Save {
    #[default]
    No,
    Wanted {
        over: Option<u64>,
    },
    Sent {
        marker: SaveMarker,
        digest: u64,
    },
}

struct Mirror {
    local: DocumentId,
    path: RelPath,
    there: Option<There>,
    /// The local revision whose text the host has.
    sent: Revision,
    /// The host's text is another one: send all of ours.
    whole: bool,
    /// A question about the text is open there; nothing more is sent.
    waiting: bool,
    /// Digest of the text the file is known to have.
    file: u64,
    /// Digest of a text whose save was never answered: the file may have it.
    perhaps: Option<u64>,
    save: Save,
    question: Option<Question>,
    problems: Option<(u64, Vec<Problem>)>,
    server: String,
}

/// Why a text is asked for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Why {
    /// It moved there and nothing was changed here.
    Follow,
    /// The person took it.
    Theirs,
    /// The person kept theirs: only its length matters.
    Mine,
    /// Rules of the folder changed it while saving.
    Rules,
    /// Connected again.
    Again,
}

enum What {
    Open,
    List(RelPath),
    Read(RelPath),
    Text(DocumentId, Why),
    Edit {
        local: DocumentId,
        sent: Revision,
        length: usize,
    },
    Save(DocumentId),
    Close,
    Tasks,
    Run,
    Stop,
}

struct Asked {
    what: What,
    at: Instant,
}

pub struct Remote {
    place: Place,
    dial: Dial,
    wake: Wake,
    link: Option<Link>,
    state: State,
    greeted: Option<String>,
    since: Instant,
    next: u64,
    asked: HashMap<u64, Asked>,
    mirrors: Vec<Mirror>,
    folders: BTreeMap<RelPath, Folder>,
    tasks: Option<Vec<Task>>,
    run: Option<Run>,
    happened: Vec<Happened>,
    /// How long an answer may take.
    pub patience: Duration,
}

impl std::fmt::Debug for Remote {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Remote")
            .field("place", &self.place)
            .field("state", &self.state)
            .finish_non_exhaustive()
    }
}

impl Remote {
    /// Connect to `place` by starting `program`.
    pub fn connect(place: Place, program: Program, wake: Wake) -> Self {
        Self::connect_with(place, link::starting(program), wake)
    }

    /// Connect by any means; `dial` is used again to connect again.
    pub fn connect_with(place: Place, dial: Dial, wake: Wake) -> Self {
        let mut remote = Self {
            place,
            dial,
            wake,
            link: None,
            state: State::Connecting,
            greeted: None,
            since: Instant::now(),
            next: 0,
            asked: HashMap::new(),
            mirrors: Vec::new(),
            folders: BTreeMap::new(),
            tasks: None,
            run: None,
            happened: Vec::new(),
            patience: Duration::from_secs(60),
        };
        remote.start();
        remote
    }

    fn start(&mut self) {
        self.state = State::Connecting;
        self.greeted = None;
        self.since = Instant::now();
        match (self.dial)(self.wake.clone()) {
            Ok(link) => self.link = Some(link),
            Err(why) => self.lose(why),
        }
    }

    /// Connect again after a lost connection. Every open document is read
    /// again there and compared; nothing here is replaced without asking.
    pub fn reconnect(&mut self) {
        if matches!(self.state, State::Lost { .. }) {
            self.start();
        }
    }

    /// An answer is expected: look again even when nothing arrives.
    pub fn waits(&self) -> bool {
        matches!(self.state, State::Connecting) || !self.asked.is_empty()
    }

    pub fn place(&self) -> &Place {
        &self.place
    }

    pub fn state(&self) -> &State {
        &self.state
    }

    pub fn tasks(&self) -> Option<&[Task]> {
        self.tasks.as_deref()
    }

    pub fn run(&self) -> Option<&Run> {
        self.run.as_ref()
    }

    /// What is in `path`; asks for it the first time.
    pub fn folder(&mut self, path: &RelPath) -> Option<&Folder> {
        if !self.folders.contains_key(path) && self.ready() {
            self.list(path.clone());
        }
        self.folders.get(path)
    }

    /// Read a folder again.
    pub fn list(&mut self, path: RelPath) {
        let call = Call::List { path: path.clone() };
        let state = match self.ask(What::List(path.clone()), call) {
            Ok(()) => Folder::Reading,
            Err(why) => Folder::Failed(why),
        };
        self.folders.insert(path, state);
    }

    /// The document `id` is one of this place.
    pub fn holds(&self, id: DocumentId) -> bool {
        self.mirrors.iter().any(|m| m.local == id)
    }

    /// The file of a document, the state of its language server and the
    /// open question.
    pub fn about(&self, id: DocumentId) -> Option<(&RelPath, &str, Option<Question>)> {
        self.mirrors
            .iter()
            .find(|m| m.local == id)
            .map(|m| (&m.path, m.server.as_str(), m.question))
    }

    pub fn documents(&self) -> impl Iterator<Item = DocumentId> {
        self.mirrors.iter().map(|m| m.local)
    }

    /// Open a file. [`Happened::Opened`] follows.
    pub fn open(&mut self, path: &RelPath) -> Result<(), String> {
        if let Some(open) = self.mirrors.iter().find(|m| m.path == *path) {
            self.happened.push(Happened::Opened(open.local));
            return Ok(());
        }
        if self.mirrors.len() >= MAX_DOCUMENTS {
            return Err("too many files of this place are open".into());
        }
        let reading = |a: &Asked| matches!(&a.what, What::Read(p) if p == path);
        if self.asked.values().any(reading) {
            return Ok(());
        }
        self.ask(What::Read(path.clone()), Call::Read { path: path.clone() })
    }

    /// Give up opening a file that is still being read.
    pub fn cancel_open(&mut self, path: &RelPath) {
        let id = self
            .asked
            .iter()
            .find_map(|(id, a)| matches!(&a.what, What::Read(p) if p == path).then_some(*id));
        if let (Some(id), Some(link)) = (id, &mut self.link) {
            link.say(ToHost::Cancel { id });
        }
    }

    /// Save a document there. Edits that have not arrived go first.
    pub fn save(&mut self, id: DocumentId) -> Result<(), String> {
        let ready = self.ready();
        let Some(mirror) = self.mirrors.iter_mut().find(|m| m.local == id) else {
            return Err("the document is not of this place".into());
        };
        if mirror.question == Some(Question::Gone) {
            return Err("the file is no longer there; use Save As to keep the text here".into());
        }
        if mirror.question.is_some() {
            return Err("choose first which text to keep".into());
        }
        if !ready || mirror.there.is_none() {
            return Err("not connected; the text is kept here".into());
        }
        if matches!(mirror.save, Save::No) {
            mirror.save = Save::Wanted { over: None };
        }
        Ok(())
    }

    /// Answer the open question about a document.
    pub fn choose(&mut self, id: DocumentId, choice: Choice) -> Result<(), String> {
        let Some(at) = self.mirrors.iter().position(|m| m.local == id) else {
            return Ok(());
        };
        let (question, there) = (self.mirrors[at].question, self.mirrors[at].there);
        let Some(there) = there else {
            return Err("not connected; the text is kept here".into());
        };
        let (call, why) = match (question, choice) {
            (None | Some(Question::Gone), _) => return Ok(()),
            (Some(Question::Changed { over }), Choice::Mine) => {
                self.mirrors[at].question = None;
                self.mirrors[at].save = Save::Wanted { over };
                return Ok(());
            }
            (Some(Question::Changed { .. }), Choice::Theirs) => {
                (Call::Reload { doc: there.doc }, Why::Theirs)
            }
            (Some(Question::Moved), choice) => (
                Call::Text { doc: there.doc },
                match choice {
                    Choice::Mine => Why::Mine,
                    Choice::Theirs => Why::Theirs,
                },
            ),
        };
        self.ask(What::Text(id, why), call)?;
        self.mirrors[at].question = None;
        self.mirrors[at].waiting = true;
        Ok(())
    }

    pub fn find_tasks(&mut self) -> Result<(), String> {
        self.ask(What::Tasks, Call::Tasks)
    }

    /// Run a task there. It never runs here.
    pub fn start_task(&mut self, task: &Task) -> Result<(), String> {
        if self.run.as_ref().is_some_and(|r| r.ended.is_none()) {
            return Err("a task is running there".into());
        }
        let call = Call::Run {
            task: task.id.clone(),
        };
        self.ask(What::Run, call)?;
        self.run = Some(Run {
            task: task.label.clone(),
            ..Run::default()
        });
        Ok(())
    }

    pub fn stop_task(&mut self) -> Result<(), String> {
        self.ask(What::Stop, Call::Stop)
    }

    #[doc(hidden)]
    pub fn link_for_test(&self) -> Option<&Link> {
        self.link.as_ref()
    }

    fn ready(&self) -> bool {
        matches!(self.state, State::Ready { .. })
    }

    fn ask(&mut self, what: What, call: Call) -> Result<(), String> {
        let Some(link) = self.link.as_mut() else {
            return Err("not connected".into());
        };
        if !matches!(self.state, State::Ready { .. }) && !matches!(what, What::Open) {
            return Err("not connected yet".into());
        }
        if self.asked.len() >= MAX_ASKED {
            return Err("the other place has not answered yet".into());
        }
        self.next += 1;
        let id = self.next;
        if !link.say(ToHost::Ask { id, call }) {
            return Err("the other place takes nothing more".into());
        }
        let at = Instant::now();
        self.asked.insert(id, Asked { what, at });
        Ok(())
    }

    /// The connection is gone. What is typed stays; what was asked is not
    /// asked again by itself.
    fn lose(&mut self, why: String) {
        self.link = None;
        self.asked.clear();
        self.folders.clear();
        self.tasks = None;
        if let Some(run) = self.run.as_mut().filter(|r| r.ended.is_none()) {
            run.ended = Some((false, "the connection was lost".into()));
        }
        for m in &mut self.mirrors {
            m.there = None;
            m.waiting = false;
            m.problems = None;
            m.server.clear();
            // A question about the file is asked again when it is still one.
            m.question = None;
            match std::mem::take(&mut m.save) {
                Save::No => {}
                Save::Wanted { .. } => self.happened.push(Happened::NotSaved(
                    m.local,
                    "the connection was lost before it was saved; the text is kept here".into(),
                )),
                Save::Sent { digest, .. } => {
                    m.perhaps = Some(digest);
                    self.happened.push(Happened::NotSaved(
                        m.local,
                        "the connection was lost while saving; it is compared when connected again"
                            .into(),
                    ));
                }
            }
        }
        self.state = State::Lost { why: why.clone() };
        self.happened.push(Happened::Lost(why));
    }

    // ---- what arrives ------------------------------------------------------

    /// Take what arrived and send what was typed. Never waits.
    pub fn poll(&mut self, ide: &mut Ide, now: Instant) -> Vec<Happened> {
        for _ in 0..AT_ONCE {
            let Some(arrived) = self.link.as_mut().and_then(|l| l.next(now)) else {
                break;
            };
            let result = match arrived {
                Arrived::Lost(why) => Err(why),
                Arrived::Message(message) => self.take(ide, message),
            };
            if let Err(why) = result {
                self.lose(why);
            }
        }
        let late = |at: Instant| now.saturating_duration_since(at) > self.patience;
        let silent = self.link.is_some() && self.greeted.is_none() && late(self.since);
        if silent || self.asked.values().any(|a| late(a.at)) {
            self.lose("the other place does not answer".into());
        }
        self.drop_closed(ide);
        for at in 0..self.mirrors.len() {
            self.pump(ide, at);
        }
        std::mem::take(&mut self.happened)
    }

    fn take(&mut self, ide: &mut Ide, message: FromHost) -> Result<(), String> {
        if self.greeted.is_none() {
            let FromHost::Hello {
                version, system, ..
            } = message
            else {
                return Err("the program there is not a workspace host".into());
            };
            if version != VERSION {
                return Err(format!(
                    "the workspace host there speaks version {version} and this Sorite version \
                     {VERSION}: both have to be of the same build"
                ));
            }
            self.greeted = Some(system);
            if let Some(link) = &mut self.link {
                link.say(ToHost::Hello { version: VERSION });
            }
            let call = Call::Open {
                folder: self.place.folder.clone(),
                trusted: self.place.trusted,
            };
            return self.ask(What::Open, call);
        }
        match message {
            FromHost::Hello { .. } => return Err("the workspace host greeted twice".into()),
            FromHost::Answer { id, answer } => {
                let asked = self.asked.remove(&id).ok_or(UNASKED)?;
                return self.answered(ide, asked.what, answer);
            }
            FromHost::Refused { id, why } => {
                let asked = self.asked.remove(&id).ok_or(UNASKED)?;
                return self.refused(ide, asked.what, why);
            }
            FromHost::Moved { doc, revision } => {
                let found = self.mirrors.iter().position(|m| {
                    // An open question there is answered with the same news.
                    !m.waiting
                        && matches!(m.save, Save::No | Save::Wanted { .. })
                        && m.there
                            .is_some_and(|t| t.doc == doc && t.revision != revision)
                });
                if let Some(at) = found {
                    self.moved(ide, at)?;
                }
            }
            FromHost::Problems {
                doc,
                revision,
                items,
                ..
            } => {
                if let Some(m) = self.there(doc) {
                    m.problems = Some((revision, items));
                }
            }
            FromHost::Server { doc, text } => {
                if let Some(m) = self.there(doc) {
                    m.server = text;
                }
            }
            FromHost::Output { text } => {
                if let Some(run) = self.run.as_mut().filter(|r| r.ended.is_none()) {
                    run.output.push_str(&text);
                    let over = run.output.len().saturating_sub(MAX_OUTPUT_KEPT);
                    if over > 0 {
                        let at = (over..run.output.len())
                            .find(|i| run.output.is_char_boundary(*i))
                            .unwrap_or(run.output.len());
                        run.output.drain(..at);
                    }
                }
            }
            FromHost::Ended { success, how } => {
                if let Some(run) = self.run.as_mut().filter(|r| r.ended.is_none()) {
                    run.ended = Some((success, how));
                }
            }
        }
        Ok(())
    }

    fn there(&mut self, doc: u64) -> Option<&mut Mirror> {
        self.mirrors
            .iter_mut()
            .find(|m| m.there.is_some_and(|t| t.doc == doc))
    }

    /// The text there is another one than the host was given.
    fn moved(&mut self, ide: &Ide, at: usize) -> Result<(), String> {
        let m = &mut self.mirrors[at];
        let (Some(there), Some(now)) = (m.there, digest(ide, m.local)) else {
            return Ok(());
        };
        if now == m.file {
            let what = What::Text(m.local, Why::Follow);
            m.waiting = true;
            return self.ask(what, Call::Text { doc: there.doc });
        }
        self.question(at, Question::Moved);
        Ok(())
    }

    fn question(&mut self, at: usize, question: Question) {
        let m = &mut self.mirrors[at];
        m.question = Some(question);
        // The person looks again before anything is written.
        m.save = Save::No;
        m.waiting = false;
        self.happened.push(Happened::Asked(m.local, question));
    }

    fn answered(&mut self, ide: &mut Ide, what: What, answer: Answer) -> Result<(), String> {
        match (what, answer) {
            (What::Open, Answer::Opened { folder }) => {
                self.state = State::Ready {
                    folder,
                    system: self.greeted.clone().unwrap_or_default(),
                };
                for at in 0..self.mirrors.len() {
                    let (local, path) = (self.mirrors[at].local, self.mirrors[at].path.clone());
                    self.ask(What::Text(local, Why::Again), Call::Read { path })?;
                    self.mirrors[at].waiting = true;
                }
            }
            (What::List(path), Answer::Listed { entries, more }) => {
                self.folders.insert(path, Folder::Read { entries, more });
            }
            (
                What::Read(path),
                Answer::Document {
                    doc,
                    revision,
                    text,
                },
            ) => {
                if self.there(doc).is_some() {
                    // Two names there for one file. One document is enough.
                    let same = self.there(doc).map(|m| m.local);
                    self.happened.extend(same.map(Happened::Opened));
                    return Ok(());
                }
                let name = PathBuf::from(&self.place.name).join(path.as_str());
                let local = ide.open_elsewhere(name, &text);
                let Some(document) = ide.document(local) else {
                    return Ok(());
                };
                self.mirrors.push(Mirror {
                    local,
                    path,
                    there: Some(There {
                        doc,
                        revision,
                        length: document.text.len_utf16(),
                    }),
                    sent: document.revision(),
                    whole: false,
                    waiting: false,
                    file: utf16_digest(document.text.rope()),
                    perhaps: None,
                    save: Save::No,
                    question: None,
                    problems: None,
                    server: String::new(),
                });
                self.happened.push(Happened::Opened(local));
            }
            (
                What::Text(local, why),
                Answer::Document {
                    doc,
                    revision,
                    text,
                },
            ) => {
                if let Some(at) = self.mirrors.iter().position(|m| m.local == local) {
                    self.text(ide, at, why, doc, revision, &text);
                }
            }
            (
                What::Edit {
                    local,
                    sent,
                    length,
                },
                Answer::Edited { revision },
            ) => {
                if let Some(m) = self.mirrors.iter_mut().find(|m| m.local == local) {
                    m.waiting = false;
                    m.sent = sent;
                    if let Some(there) = &mut m.there {
                        there.revision = revision;
                        there.length = length;
                    }
                }
            }
            (What::Save(local), Answer::Saved { revision }) => {
                return self.saved(ide, local, revision);
            }
            (What::Tasks, Answer::Tasks { looking: true, .. }) => {
                return self.ask(What::Tasks, Call::Tasks);
            }
            (What::Tasks, Answer::Tasks { tasks, .. }) => self.tasks = Some(tasks),
            (What::Close | What::Run | What::Stop, Answer::Done) => {}
            _ => return Err("the workspace host answered something else".into()),
        }
        Ok(())
    }

    /// The text there arrived.
    fn text(&mut self, ide: &mut Ide, at: usize, why: Why, doc: u64, revision: u64, text: &str) {
        let m = &mut self.mirrors[at];
        m.waiting = false;
        let Some(here) = ide.document(m.local) else {
            return;
        };
        let theirs = ide_core::text::Document::from_text(text);
        let (now, there) = (utf16_digest(here.text.rope()), utf16_digest(theirs.rope()));
        m.there = Some(There {
            doc,
            revision,
            length: theirs.len_utf16(),
        });
        if m.perhaps.take() == Some(there) {
            // The save did arrive.
            m.file = there;
        }
        let untouched = match why {
            Why::Follow | Why::Again => now == m.file,
            Why::Theirs => true,
            Why::Mine => false,
            Why::Rules => here.revision() == m.sent,
        };
        if now == there {
            // It is in the file: also a save whose answer was lost.
            m.file = there;
            m.sent = here.revision();
            m.whole = false;
            if let Some((marker, _)) = ide.elsewhere_saving(m.local) {
                ide.elsewhere_saved(m.local, marker);
            }
        } else if untouched {
            m.file = there;
            m.whole = false;
            ide.elsewhere_replaced(m.local, text);
            if let Some(document) = ide.document(m.local) {
                m.sent = document.revision();
            }
        } else if why == Why::Again && there != m.file || why == Why::Follow {
            self.question(at, Question::Moved);
        } else {
            // The person's text stands, against the text that is there.
            m.file = there;
            m.whole = true;
        }
    }

    fn saved(&mut self, ide: &mut Ide, local: DocumentId, revision: u64) -> Result<(), String> {
        let Some(m) = self.mirrors.iter_mut().find(|m| m.local == local) else {
            return Ok(());
        };
        let (Save::Sent { marker, digest }, Some(there)) =
            (std::mem::take(&mut m.save), m.there.as_mut())
        else {
            return Ok(());
        };
        self.happened.push(Happened::Saved(local));
        if there.revision == revision {
            ide.elsewhere_saved(local, marker);
            m.file = digest;
            return Ok(());
        }
        // The folder's own rules, such as a last line break, changed it.
        there.revision = revision;
        m.waiting = true;
        let doc = there.doc;
        self.ask(What::Text(local, Why::Rules), Call::Text { doc })
    }

    fn refused(&mut self, ide: &Ide, what: What, why: Refusal) -> Result<(), String> {
        let find = |mirrors: &[Mirror], id| mirrors.iter().position(|m| m.local == id);
        match what {
            // Without its folder a connection is of no use.
            What::Open => return Err(format!("the folder did not open there: {why}")),
            What::List(path) => {
                self.folders.insert(path, Folder::Failed(why.to_string()));
            }
            What::Read(path) => {
                if why != Refusal::Cancelled {
                    let text = format!("{path} did not open: {why}");
                    self.happened.push(Happened::Notice(text));
                }
            }
            What::Text(id, Why::Again) if why == Refusal::NotFound => {
                if let Some(at) = find(&self.mirrors, id) {
                    self.question(at, Question::Gone);
                }
            }
            What::Text(id, _) => {
                if let Some(at) = find(&self.mirrors, id) {
                    // Still unknown which text is there: the question stays.
                    self.question(at, Question::Moved);
                    let text = format!("the text there could not be read: {why}");
                    self.happened.push(Happened::Notice(text));
                }
            }
            What::Edit { local, .. } => {
                if let Some(at) = find(&self.mirrors, local) {
                    self.mirrors[at].waiting = false;
                    match why {
                        Refusal::Stale { .. } => self.moved(ide, at)?,
                        why => return Err(format!("an edit was refused there: {why}")),
                    }
                }
            }
            What::Save(id) => {
                let Some(at) = find(&self.mirrors, id) else {
                    return Ok(());
                };
                self.mirrors[at].save = Save::No;
                match why {
                    Refusal::Changed { over } => self.question(at, Question::Changed { over }),
                    Refusal::Stale { .. } => self.moved(ide, at)?,
                    why => self
                        .happened
                        .push(Happened::NotSaved(id, format!("not saved there: {why}"))),
                }
            }
            What::Tasks => {
                self.tasks = Some(Vec::new());
                self.happened
                    .push(Happened::Notice(format!("no tasks there: {why}")));
            }
            What::Run => {
                if let Some(run) = &mut self.run {
                    run.ended = Some((false, format!("it did not start there: {why}")));
                }
            }
            What::Close | What::Stop => {}
        }
        Ok(())
    }

    // ---- what is sent ------------------------------------------------------

    /// Documents the person closed, or gave a file here with Save As.
    fn drop_closed(&mut self, ide: &Ide) {
        let mut at = 0;
        while at < self.mirrors.len() {
            if ide.is_elsewhere(self.mirrors[at].local) {
                at += 1;
                continue;
            }
            let m = self.mirrors.remove(at);
            if let Some(there) = m.there {
                // When it cannot be asked, the end of the connection does it.
                let _ = self.ask(What::Close, Call::Close { doc: there.doc });
            }
        }
    }

    /// Send what was typed since, then a wanted save, one after the other.
    fn pump(&mut self, ide: &mut Ide, at: usize) {
        let m = &mut self.mirrors[at];
        let (Some(there), Some(document)) = (m.there, ide.document(m.local)) else {
            return;
        };
        if m.waiting || m.question.is_some() || matches!(m.save, Save::Sent { .. }) {
            return;
        }
        let (local, now) = (m.local, document.revision());
        if m.whole || now != m.sent {
            let length = document.text.len_utf16();
            if document.text.len_bytes() > MAX_TEXT {
                if matches!(m.save, Save::Wanted { .. }) {
                    m.save = Save::No;
                    let text = "it is too large for the other place; the text is kept here";
                    self.happened.push(Happened::NotSaved(local, text.into()));
                }
                return;
            }
            let feed = (!m.whole)
                .then(|| ide.replica_changes_since(local, m.sent))
                .flatten()
                .filter(|c| c.len() <= MAX_CHANGES);
            let changes = match feed {
                Some(feed) => feed
                    .into_iter()
                    .map(|c| Change {
                        from: c.from_utf16,
                        to: c.to_utf16,
                        insert: c.insert,
                    })
                    .collect(),
                // Too much happened for a list of it.
                None => vec![Change {
                    from: 0,
                    to: there.length,
                    insert: document.text.text(),
                }],
            };
            let what = What::Edit {
                local,
                sent: now,
                length,
            };
            let call = Call::Edit {
                doc: there.doc,
                base: there.revision,
                changes,
            };
            if self.ask(what, call).is_ok() {
                self.mirrors[at].waiting = true;
                self.mirrors[at].whole = false;
            }
            return;
        }
        if let Save::Wanted { over } = m.save {
            let digest = utf16_digest(document.text.rope());
            let Some((marker, _)) = ide.elsewhere_saving(local) else {
                return;
            };
            let call = Call::Save {
                doc: there.doc,
                revision: there.revision,
                over,
            };
            if self.ask(What::Save(local), call).is_ok() {
                self.mirrors[at].save = Save::Sent { marker, digest };
            }
            return;
        }
        // Marks belong to one text: they wait until both have it.
        if let Some((_, items)) = m.problems.take_if(|(r, _)| *r == there.revision) {
            let rope = document.text.rope();
            let char_at = |at| ide_core::text::checked_utf16_offset_to_char(rope, at);
            let problems = items
                .into_iter()
                .filter_map(|p| {
                    Some(DocumentDiagnostic {
                        range: char_at(p.from)?..char_at(p.to)?,
                        severity: match p.level {
                            Level::Error => Severity::Error,
                            Level::Warning => Severity::Warning,
                            Level::Information => Severity::Information,
                            Level::Hint => Severity::Hint,
                        },
                        message: p.message,
                        source: p.source,
                        code: p.code,
                        unnecessary: p.faded,
                    })
                })
                .collect();
            ide.elsewhere_problems(local, problems);
        }
    }
}

const UNASKED: &str = "the workspace host answered what was not asked";

fn digest(ide: &Ide, id: DocumentId) -> Option<u64> {
    ide.document(id).map(|d| utf16_digest(d.text.rope()))
}
