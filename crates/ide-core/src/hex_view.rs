//! Hex Editor (`sorite.hex-editor`, P4E-058): the host's side of showing a
//! file as bytes. Finding, reading numbers and comparing are `ide_hex`.
//!
//! A file is read in pages on a background lane, each time through a file
//! that is opened anew and is still what it was when it was first looked at.
//! So a file of any size takes the same memory, no handle is kept that would
//! hold a file on Windows, and pages of two versions are never mixed.
//! Nothing is written.

use std::collections::HashMap;
use std::fs::File;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::time::{Duration, Instant};

use ide_hex::compare::{self, Comparison};
use ide_hex::find::{self, Pattern};
use ide_hex::{Failure, read_at};

use super::Ide;
use crate::background::{Job, JobId, Outcome};
use crate::binary_explorer::Stamp;
use crate::commands::{CommandDescriptor, CommandSource};
use crate::workspace_fs::WorkspaceFs;

/// What the window shows.
pub use ide_hex as tools;

pub const EXTENSION: &str = "sorite.hex-editor";
const COMMAND_OWNER: &str = EXTENSION;
/// Asks for a file and shows its bytes.
pub const OPEN: &str = "sorite.hex-editor.open";
/// Shows the bytes of the file in the active tab.
pub const OPEN_ACTIVE: &str = "sorite.hex-editor.open-active";
const COMMANDS: [(&str, &str); 2] = [
    (OPEN, "Open a File as Hex"),
    (OPEN_ACTIVE, "Show the Active File as Hex"),
];

/// Bytes read at once.
pub const PAGE: u64 = 64 * 1024;
/// Pages kept of one file: 4 MiB.
pub const PAGES: usize = 64;
/// Files shown as bytes at once, those that one is compared with among them.
pub const MAX_OPEN: usize = 32;
/// How often a file that is shown is looked at for changes.
pub const LOOK: Duration = Duration::from_secs(2);

/// A file that is shown as bytes.
pub type BytesId = u64;

/// Where something was found.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Found {
    /// Nothing, when it is not in the file.
    pub at: Option<u64>,
    /// How many bytes it covers.
    pub len: u64,
    /// The search went past the end, or the beginning, of the file.
    pub wrapped: bool,
}

/// What a file is compared with.
#[derive(Debug, Clone)]
pub struct Compared {
    /// The other file, which has pages of its own.
    pub with: BytesId,
    pub comparison: Arc<Comparison>,
}

/// What is done with the whole file at this moment.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Doing {
    Finding,
    Comparing,
}

struct Running {
    job: JobId,
    stop: Arc<AtomicBool>,
    reached: Arc<AtomicU64>,
}

/// A file that is shown, and what was read of it.
pub struct Bytes {
    pub path: PathBuf,
    root: PathBuf,
    /// It is in none of the open folders.
    outside: bool,
    stamp: Stamp,
    pages: HashMap<u64, (u64, Arc<[u8]>)>,
    /// Counts the uses of pages.
    used: u64,
    wanted: Vec<u64>,
    reading: Option<Running>,
    doing: Option<(Doing, Running)>,
    found: Option<Found>,
    compared: Option<Compared>,
    failed: Option<String>,
    /// Its own bytes could not be read: they are not asked for again.
    blocked: bool,
    changed: bool,
    looked: Option<Instant>,
}

impl std::fmt::Debug for Bytes {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            f,
            "Bytes({}, {} pages)",
            self.path.display(),
            self.pages.len()
        )
    }
}

impl Bytes {
    fn new(of: Of) -> Self {
        Self {
            path: of.path,
            root: of.root,
            outside: of.outside,
            stamp: of.stamp,
            pages: HashMap::new(),
            used: 0,
            wanted: Vec::new(),
            reading: None,
            doing: None,
            found: None,
            compared: None,
            failed: None,
            blocked: false,
            changed: false,
            looked: None,
        }
    }

    pub fn name(&self) -> String {
        let name = self.path.file_name().unwrap_or(self.path.as_os_str());
        name.to_string_lossy().into_owned()
    }

    /// How many bytes the file has.
    pub fn size(&self) -> u64 {
        self.stamp.len
    }

    /// The byte at `at`, when its page was read.
    pub fn byte(&self, at: u64) -> Option<u8> {
        let (_, page) = self.pages.get(&(at / PAGE))?;
        page.get((at % PAGE) as usize).copied()
    }

    /// The bytes from `at` on, up to the first one that was not read.
    pub fn some(&self, at: u64, most: usize) -> Vec<u8> {
        (0..most as u64)
            .map_while(|i| self.byte(at.checked_add(i)?))
            .collect()
    }

    /// Pages in memory.
    pub fn pages(&self) -> usize {
        self.pages.len()
    }

    pub fn found(&self) -> Option<&Found> {
        self.found.as_ref()
    }

    pub fn compared(&self) -> Option<&Compared> {
        self.compared.as_ref()
    }

    /// Why something could not be read.
    pub fn failure(&self) -> Option<&str> {
        self.failed.as_deref()
    }

    /// The file on disk is another one than what is shown.
    pub fn changed(&self) -> bool {
        self.changed
    }

    /// What is done with the whole file, and how many bytes it reached.
    pub fn doing(&self) -> Option<(Doing, u64)> {
        let (what, run) = self.doing.as_ref()?;
        Some((*what, run.reached.load(Ordering::Relaxed)))
    }

    /// Whether pages are on their way.
    pub fn is_reading(&self) -> bool {
        self.reading.is_some()
    }

    fn keep(&mut self, page: u64, bytes: Arc<[u8]>) {
        self.used += 1;
        self.pages.insert(page, (self.used, bytes));
        while self.pages.len() > PAGES {
            let oldest = self.pages.iter().min_by_key(|(_, (used, _))| *used);
            let Some(oldest) = oldest.map(|(n, _)| *n) else {
                break;
            };
            self.pages.remove(&oldest);
        }
    }
}

/// A file to read, and what it has to be.
#[derive(Debug, Clone)]
struct Of {
    root: PathBuf,
    path: PathBuf,
    outside: bool,
    stamp: Stamp,
}

enum Ask {
    Pages(Vec<u64>),
    Find {
        pattern: Pattern,
        from: u64,
        back: bool,
    },
    Compare(Of),
}

enum Answer {
    Pages(Vec<(u64, Arc<[u8]>)>),
    Found(Found),
    Compared(Comparison),
}

enum Wrong {
    Cancelled,
    /// It is not the file that is shown any more.
    Changed(PathBuf),
    Cannot(String),
}

impl From<Failure> for Wrong {
    fn from(f: Failure) -> Self {
        match f {
            Failure::Cancelled => Self::Cancelled,
            Failure::Read(e) => Self::Cannot(format!("The file cannot be read: {e}.")),
        }
    }
}

pub(crate) struct Work {
    id: BytesId,
    of: Of,
    ask: Ask,
    stop: Arc<AtomicBool>,
    reached: Arc<AtomicU64>,
}

impl std::fmt::Debug for Work {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Work({})", self.of.path.display())
    }
}

pub(crate) struct Done {
    id: BytesId,
    answer: Result<Answer, Wrong>,
}

impl Of {
    /// Open the file, when it is still the one that is shown.
    fn open(&self) -> Result<File, Wrong> {
        let cannot = |e: &dyn std::fmt::Display| {
            Wrong::Cannot(format!("{} cannot be read: {e}.", self.path.display()))
        };
        let files = WorkspaceFs::open(&self.root).map_err(|e| cannot(&e))?;
        let rel = files.relative(&self.path).map_err(|e| cannot(&e))?;
        let file = files.open_regular(&rel).map_err(|e| cannot(&e))?;
        self.same(&file)?;
        Ok(file)
    }

    fn same(&self, file: &File) -> Result<(), Wrong> {
        let meta = file.metadata().map_err(Failure::Read)?;
        match Stamp::of(&meta) == self.stamp {
            true => Ok(()),
            false => Err(Wrong::Changed(self.path.clone())),
        }
    }
}

impl Work {
    pub(crate) fn is_scan(&self) -> bool {
        !matches!(self.ask, Ask::Pages(_))
    }

    pub(crate) fn run(self) -> Done {
        Done {
            id: self.id,
            answer: self.answer(),
        }
    }

    fn answer(&self) -> Result<Answer, Wrong> {
        let mut file = self.of.open()?;
        let mut told = |at: u64| {
            self.reached.store(at, Ordering::Relaxed);
            !self.stop.load(Ordering::Relaxed)
        };
        let answer = match &self.ask {
            Ask::Pages(pages) => {
                let mut out = Vec::new();
                for page in pages {
                    if !told(0) {
                        return Err(Wrong::Cancelled);
                    }
                    let at = page * PAGE;
                    let mut bytes =
                        vec![0; self.of.stamp.len.saturating_sub(at).min(PAGE) as usize];
                    let got = read_at(&mut file, at, &mut bytes).map_err(Failure::Read)?;
                    bytes.truncate(got);
                    out.push((*page, bytes.into()));
                }
                Answer::Pages(out)
            }
            Ask::Find {
                pattern,
                from,
                back,
            } => Answer::Found(self.find(&mut file, pattern, *from, *back)?),
            Ask::Compare(with) => {
                let mut other = with.open()?;
                let (old, new) = (self.of.stamp.len, with.stamp.len);
                let c = compare::compare((&mut file, old), (&mut other, new), &mut told)?;
                with.same(&other)?;
                Answer::Compared(c)
            }
        };
        self.of.same(&file)?;
        Ok(answer)
    }

    /// Look from a place to the end, and then from the other end to there.
    fn find(
        &self,
        file: &mut File,
        pattern: &Pattern,
        from: u64,
        back: bool,
    ) -> Result<Found, Failure> {
        let size = self.of.stamp.len;
        let stopped = || self.stop.load(Ordering::Relaxed);
        let mut told = |at: u64| {
            let done = if back {
                from.saturating_sub(at)
            } else {
                at - from
            };
            self.reached.store(done, Ordering::Relaxed);
            !stopped()
        };
        let first = match back {
            true => find::backward(file, pattern, from, &mut told)?,
            false => find::forward(file, pattern, from, &mut told)?,
        };
        let len = pattern.len() as u64;
        if first.is_some() {
            return Ok(Found {
                at: first,
                len,
                wrapped: false,
            });
        }
        // The rest ends where the search began.
        let mut told = |at: u64| {
            let (done, more) = match back {
                true => (from + (size - at), at > from),
                false => (size - from + at, at < from),
            };
            self.reached.store(done, Ordering::Relaxed);
            more && !stopped()
        };
        let second = match back {
            true => find::backward(file, pattern, size, &mut told),
            false => find::forward(file, pattern, 0, &mut told),
        };
        let second = match second {
            Ok(at) => at.filter(|at| (*at < from) != back),
            Err(Failure::Cancelled) if !stopped() => None,
            Err(e) => return Err(e),
        };
        Ok(Found {
            at: second,
            len,
            wrapped: second.is_some(),
        })
    }
}

/// Empty while the extension is off.
#[derive(Debug, Default)]
pub(crate) struct HexView {
    on: bool,
    open: HashMap<BytesId, Bytes>,
    next: BytesId,
}

impl Ide {
    pub fn hex_view_on(&self) -> bool {
        self.hex_view.on
    }

    /// Register the commands while the extension is on, and forget every
    /// file when it goes.
    pub(crate) fn hex_view_sync(&mut self) {
        let want = (self.extensions.records().iter()).any(|r| r.id == EXTENSION && r.is_enabled());
        if want == self.hex_view.on {
            return;
        }
        self.hex_view.on = want;
        if want {
            let all = COMMANDS.map(|(id, title)| {
                CommandDescriptor::frontend(COMMAND_OWNER, id, title, "View", &[])
            });
            for err in self.register_commands(all) {
                debug_assert!(false, "Hex Editor command: {err}");
            }
        } else {
            let all: Vec<BytesId> = self.hex_view.open.keys().copied().collect();
            for id in all {
                self.close_bytes(id);
            }
            self.hex_view.open = HashMap::new();
            for (id, _) in COMMANDS {
                self.unregister_command(id, &CommandSource::Frontend(COMMAND_OWNER.into()));
            }
        }
    }

    /// Show a file as bytes. A file that is shown already is that one.
    ///
    /// # Errors
    ///
    /// Why it is not shown.
    pub fn open_bytes(&mut self, path: &Path) -> Result<BytesId, String> {
        let of = self.bytes_path(path)?;
        let others: Vec<BytesId> = (self.hex_view.open.values())
            .filter_map(|b| b.compared.as_ref().map(|c| c.with))
            .collect();
        let known = (self.hex_view.open.iter())
            .find(|(id, b)| b.path == of.path && !others.contains(id))
            .map(|(id, _)| *id);
        match known {
            Some(id) => Ok(id),
            None => self.add_bytes(of),
        }
    }

    fn add_bytes(&mut self, of: Of) -> Result<BytesId, String> {
        if self.hex_view.open.len() >= MAX_OPEN {
            return Err(format!(
                "At most {MAX_OPEN} files are shown as bytes at once. Close one first."
            ));
        }
        self.hex_view.next += 1;
        let id = self.hex_view.next;
        self.hex_view.open.insert(id, Bytes::new(of));
        Ok(id)
    }

    /// The file, and the folder it is read through. A person may look at any
    /// file they can read, as with text: one outside of the open folders is
    /// read through the folder that holds it.
    fn bytes_path(&self, path: &Path) -> Result<Of, String> {
        if !self.hex_view.on {
            return Err("Hex Editor is off.".into());
        }
        let up = |c| matches!(c, std::path::Component::ParentDir);
        if !path.is_absolute() || path.components().any(up) {
            return Err("The path must be a whole one, without `..`.".into());
        }
        let cannot = |e: &dyn std::fmt::Display| format!("{} cannot be read: {e}.", path.display());
        let inside = self
            .owner_root_respelled(path)
            .map(|(w, p)| (w.root().to_path_buf(), p));
        let outside = inside.is_none();
        let (root, path) = match inside {
            Some((root, path)) => {
                let request =
                    crate::access::Request::new(crate::artifacts::INSPECT_ACCESS).at(&path);
                self.check(&crate::access::user(), request)
                    .map_err(|e| crate::access::reason(&e))?;
                (root, path)
            }
            None => {
                let path = crate::workspace::canonicalize(path).map_err(|e| cannot(&e))?;
                let root = path.parent().ok_or("This is a folder.")?.to_path_buf();
                (root, path)
            }
        };
        let meta = std::fs::symlink_metadata(&path).map_err(|e| cannot(&e))?;
        if !meta.is_file() {
            return Err(format!("{} is not a file.", path.display()));
        }
        Ok(Of {
            root,
            path,
            outside,
            stamp: Stamp::of(&meta),
        })
    }

    pub fn bytes(&self, id: BytesId) -> Option<&Bytes> {
        self.hex_view.open.get(&id)
    }

    /// Files that are shown, and those they are compared with.
    pub fn bytes_open(&self) -> usize {
        self.hex_view.open.len()
    }

    pub fn close_bytes(&mut self, id: BytesId) {
        let Some(bytes) = self.hex_view.open.remove(&id) else {
            return;
        };
        for run in bytes.reading.iter().chain(bytes.doing.iter().map(|d| &d.1)) {
            self.stop_bytes(run);
        }
        if let Some(compared) = bytes.compared {
            self.close_bytes(compared.with);
        }
    }

    fn stop_bytes(&self, run: &Running) {
        run.stop.store(true, Ordering::Relaxed);
        self.background.cancel(run.job);
    }

    /// Have the bytes from `from` up to `to` read, unless they were. What was
    /// wanted before and was not begun is given up. Cheap, so a window asks
    /// each time it draws.
    pub fn want_bytes(&mut self, id: BytesId, from: u64, to: u64) {
        let Some(bytes) = self.hex_view.open.get_mut(&id) else {
            return;
        };
        let to = to.min(bytes.stamp.len);
        if from >= to || bytes.changed || bytes.blocked {
            bytes.wanted.clear();
            return;
        }
        let pages = from / PAGE..=(to - 1) / PAGE;
        // No more than are kept, or they would push each other out.
        let pages = pages.take(PAGES / 2);
        bytes.used += 1;
        let used = bytes.used;
        bytes.wanted.clear();
        for page in pages {
            match bytes.pages.get_mut(&page) {
                Some((at, _)) => *at = used,
                None => bytes.wanted.push(page),
            }
        }
        self.read_bytes(id);
    }

    fn read_bytes(&mut self, id: BytesId) {
        let Some(bytes) = self.hex_view.open.get_mut(&id) else {
            return;
        };
        if bytes.reading.is_some() || bytes.wanted.is_empty() {
            return;
        }
        let pages = std::mem::take(&mut bytes.wanted);
        // When Sorite is busy, the window asks again with its next frame.
        if let Ok(run) = self.start_bytes(id, Ask::Pages(pages))
            && let Some(bytes) = self.hex_view.open.get_mut(&id)
        {
            bytes.reading = Some(run);
        }
    }

    fn start_bytes(&mut self, id: BytesId, ask: Ask) -> Result<Running, String> {
        let bytes = self.hex_view.open.get(&id).ok_or("The file is closed.")?;
        let stop = Arc::new(AtomicBool::new(false));
        let reached = Arc::new(AtomicU64::new(0));
        let work = Work {
            id,
            of: bytes.of(),
            ask,
            stop: Arc::clone(&stop),
            reached: Arc::clone(&reached),
        };
        let job = (self.background.submit(Job::Bytes(Box::new(work))))
            .map_err(|_| "Sorite is busy. Try again in a moment.")?;
        self.jobs.insert(job, super::PendingJob::Bytes);
        Ok(Running { job, stop, reached })
    }

    /// Look for bytes from `from` on, or before it, and then in the rest of
    /// the file. The answer is [`Bytes::found`].
    ///
    /// # Errors
    ///
    /// Why it is not looked for.
    pub fn find_bytes(
        &mut self,
        id: BytesId,
        pattern: Pattern,
        from: u64,
        back: bool,
    ) -> Result<(), String> {
        self.cancel_bytes(id);
        let size = self.bytes(id).map_or(0, Bytes::size);
        let from = from.min(size);
        let run = self.start_bytes(
            id,
            Ask::Find {
                pattern,
                from,
                back,
            },
        )?;
        if let Some(bytes) = self.hex_view.open.get_mut(&id) {
            (bytes.found, bytes.failed) = (None, None);
            bytes.doing = Some((Doing::Finding, run));
        }
        Ok(())
    }

    /// Forget what was found.
    pub fn forget_found_bytes(&mut self, id: BytesId) {
        if let Some(bytes) = self.hex_view.open.get_mut(&id) {
            bytes.found = None;
        }
    }

    /// Compare a file that is shown with another one. The answer is
    /// [`Bytes::compared`].
    ///
    /// # Errors
    ///
    /// Why it is not compared.
    pub fn compare_bytes(&mut self, id: BytesId, with: &Path) -> Result<(), String> {
        let with = self.bytes_path(with)?;
        let shown = self.bytes(id).ok_or("The file is closed.")?;
        if shown.path == with.path {
            return Err("This is the file that is shown. Choose another one.".into());
        }
        self.forget_compared_bytes(id);
        self.cancel_bytes(id);
        let other = self.add_bytes(with.clone())?;
        let run = match self.start_bytes(id, Ask::Compare(with)) {
            Ok(run) => run,
            Err(why) => {
                self.close_bytes(other);
                return Err(why);
            }
        };
        if let Some(bytes) = self.hex_view.open.get_mut(&id) {
            bytes.compared = Some(Compared {
                with: other,
                comparison: Arc::default(),
            });
            bytes.failed = None;
            bytes.doing = Some((Doing::Comparing, run));
        }
        Ok(())
    }

    /// End the comparison.
    pub fn forget_compared_bytes(&mut self, id: BytesId) {
        let Some(bytes) = self.hex_view.open.get_mut(&id) else {
            return;
        };
        if let Some(compared) = bytes.compared.take() {
            self.close_bytes(compared.with);
        }
    }

    /// Stop looking for bytes or comparing.
    pub fn cancel_bytes(&mut self, id: BytesId) {
        let Some(bytes) = self.hex_view.open.get_mut(&id) else {
            return;
        };
        if let Some((what, run)) = bytes.doing.take() {
            self.stop_bytes(&run);
            if what == Doing::Comparing {
                self.forget_compared_bytes(id);
            }
        }
    }

    /// Show the file as it is now. What was found and compared is forgotten.
    ///
    /// # Errors
    ///
    /// Why it cannot be shown any more.
    pub fn reload_bytes(&mut self, id: BytesId) -> Result<(), String> {
        let shown = self.bytes(id).ok_or("The file is closed.")?;
        let of = self.bytes_path(&shown.path.clone())?;
        self.cancel_bytes(id);
        self.forget_compared_bytes(id);
        if let Some(run) = self
            .hex_view
            .open
            .get_mut(&id)
            .and_then(|b| b.reading.take())
        {
            self.stop_bytes(&run);
        }
        if let Some(bytes) = self.hex_view.open.get_mut(&id) {
            *bytes = Bytes::new(of);
        }
        Ok(())
    }

    /// Look whether the file is another one by now: at most every 2 seconds,
    /// and only while the window asks.
    pub fn look_at_bytes(&mut self, id: BytesId, now: Instant) {
        let Some(bytes) = self.hex_view.open.get_mut(&id) else {
            return;
        };
        if (bytes.looked).is_none_or(|at| now.saturating_duration_since(at) >= LOOK) {
            bytes.looked = Some(now);
            let meta = std::fs::symlink_metadata(&bytes.path);
            let same = meta.is_ok_and(|m| m.is_file() && Stamp::of(&m) == bytes.stamp);
            bytes.changed = !same;
        }
    }

    pub(super) fn finish_bytes(&mut self, job: JobId, outcome: Outcome) {
        let Outcome::Bytes(done) = outcome else {
            // Stopped before it began.
            return;
        };
        let id = done.id;
        let Some(bytes) = self.hex_view.open.get_mut(&id) else {
            return;
        };
        let is = |run: &Running| run.job == job;
        let own = bytes.reading.as_ref().is_some_and(is);
        let mut comparing = false;
        if own {
            bytes.reading = None;
        } else if bytes.doing.as_ref().is_some_and(|(_, run)| is(run)) {
            let done = bytes.doing.take();
            comparing = done.is_some_and(|(what, _)| what == Doing::Comparing);
        } else {
            // Given up, or asked anew since.
            return;
        }
        let end = comparing && done.answer.is_err();
        match done.answer {
            Ok(Answer::Pages(pages)) => {
                for (page, read) in pages {
                    bytes.keep(page, read);
                }
            }
            Ok(Answer::Found(found)) => bytes.found = Some(found),
            Ok(Answer::Compared(comparison)) => {
                if let Some(c) = &mut bytes.compared {
                    c.comparison = Arc::new(comparison);
                }
            }
            Err(Wrong::Cancelled) => {}
            Err(Wrong::Changed(path)) if path == bytes.path => bytes.changed = true,
            Err(Wrong::Changed(path)) => {
                bytes.failed = Some(format!("{} changed while it was compared.", path.display()));
            }
            Err(Wrong::Cannot(why)) => {
                bytes.blocked = own;
                bytes.failed = Some(why);
            }
        }
        if end {
            self.forget_compared_bytes(id);
        }
        self.read_bytes(id);
    }

    /// Permissions or folders changed: close what may no longer be read, and
    /// what was in a folder that is closed.
    pub(crate) fn recheck_bytes(&mut self) {
        let open: Vec<(BytesId, Of)> = (self.hex_view.open.iter())
            .map(|(id, b)| (*id, b.of()))
            .collect();
        for (id, of) in open {
            let request =
                crate::access::Request::new(crate::artifacts::INSPECT_ACCESS).at(&of.path);
            if !of.outside && self.check(&crate::access::user(), request).is_err() {
                self.close_bytes(id);
            }
        }
    }
}

impl Bytes {
    fn of(&self) -> Of {
        Of {
            root: self.root.clone(),
            path: self.path.clone(),
            outside: self.outside,
            stamp: self.stamp,
        }
    }
}
