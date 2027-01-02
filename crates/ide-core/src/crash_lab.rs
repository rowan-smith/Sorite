//! Crash Lab (`sorite.crash-lab`, P4E-055): the host's side. What a program
//! was doing when it crashed is read by `ide_artifacts_native::crash` on a
//! background lane. Here is which file is looked at, which programs may be
//! read for it, and which source files its lines belong to.
//!
//! A crash file is a picture of memory and can hold secrets. It is read in
//! place when a person asks, never copied, and nothing of it is stored, sent
//! or shown to a model. No debugger is started.

use std::collections::HashMap;
use std::fs::File;
use std::io::{Read as _, Seek as _};
use std::path::{Component, Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::SystemTime;

use ide_artifacts_native::crash::{self, Core, Crash, Module};
use ide_artifacts_native::size::Failure;
use ide_contracts::Origin;

use super::Ide;
use super::binary_explorer::Stamp;
use crate::background::{Job, JobId, Outcome};
use crate::commands::{CommandDescriptor, CommandSource};
use crate::presentation::{Dock, Presentation, ViewContent, ViewDescriptor};
use crate::workspace_fs::WorkspaceFs;

/// What the window shows.
pub use ide_artifacts_native::crash as tools;

pub const EXTENSION: &str = "sorite.crash-lab";
const COMMAND_OWNER: &str = EXTENSION;
/// The tool window.
pub const VIEW: &str = "sorite.crash-lab.crash";
/// Asks for a crash file, or for the text of a panic.
pub const SHOW: &str = "sorite.crash-lab.show";
/// Asks for the program that a crash belongs to.
pub const PROGRAM: &str = "sorite.crash-lab.program";
/// Copies what is shown, without paths of this computer.
pub const COPY: &str = "sorite.crash-lab.copy";
const COMMANDS: [(&str, &str); 3] = [
    (SHOW, "Open a Crash"),
    (PROGRAM, "Choose the Program of the Crash"),
    (COPY, "Copy Crash Report"),
];
/// The text of a panic, in a file or pasted.
pub const MAX_TEXT: usize = 4 * 1024 * 1024;

/// Where Linux keeps the libraries that programs share. Their tables are
/// needed to get through them. Only a file with the build id that the crash
/// names is used.
const LIBRARIES: [&str; 6] = [
    "/usr/lib",
    "/usr/lib64",
    "/usr/local/lib",
    "/lib",
    "/lib64",
    "/nix/store",
];

/// What is known of a source file that a stack names.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Source {
    /// The one in an open folder.
    pub path: PathBuf,
    /// It was changed after the program was built, or after the text of the
    /// panic was written, so its lines may be others.
    pub newer: bool,
    /// The program was built in another folder: the end of the path fits.
    pub by_end: bool,
}

/// A crash, and what belongs to it.
#[derive(Debug, Clone)]
pub struct Read {
    /// `None`: it was pasted.
    pub path: Option<PathBuf>,
    pub crash: Arc<Crash>,
    /// The source files that are in an open folder, by the names that the
    /// stacks use.
    pub sources: Arc<HashMap<String, Source>>,
    /// The program that a person chose for it.
    pub program: Option<PathBuf>,
}

enum What {
    /// The folder that it is in, and the file.
    File(PathBuf, PathBuf),
    Text(String),
}

pub(crate) struct Work {
    what: What,
    /// The open folders that may be read.
    roots: Vec<PathBuf>,
    program: Option<(PathBuf, PathBuf)>,
    stop: Arc<AtomicBool>,
}

impl std::fmt::Debug for Work {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match &self.what {
            What::File(_, path) => write!(f, "Crash({})", path.display()),
            What::Text(_) => f.write_str("Crash(text)"),
        }
    }
}

pub(crate) struct Done {
    stop: Arc<AtomicBool>,
    result: Result<Read, Failure>,
}

fn name_of(path: &Path) -> String {
    let name = path.file_name().unwrap_or(path.as_os_str());
    name.to_string_lossy().into_owned()
}

fn cannot(path: &Path, why: &dyn std::fmt::Display) -> Failure {
    Failure::Cannot(format!("{} cannot be read: {why}.", name_of(path)))
}

/// Open `path` inside `root`, without following a link out of it.
fn open(root: &Path, path: &Path) -> Result<File, Failure> {
    let files = WorkspaceFs::open(root).map_err(|e| cannot(path, &e))?;
    let rel = files.relative(path).map_err(|e| cannot(path, &e))?;
    files.open_regular(&rel).map_err(|e| cannot(path, &e))
}

/// A library of the system, where the crash says it was.
fn library(path: &Path) -> Option<(File, PathBuf)> {
    if !cfg!(target_os = "linux") || !path.is_absolute() {
        return None;
    }
    // Where it really is: a link may not lead out of those folders.
    let path = std::fs::canonicalize(path).ok()?;
    let known = LIBRARIES.iter().any(|folder| path.starts_with(folder));
    if !known || !std::fs::metadata(&path).ok()?.is_file() {
        return None;
    }
    Some((File::open(&path).ok()?, path))
}

/// The last part of a path, of this system or of another one.
pub fn last(path: &str) -> &str {
    path.rsplit(['/', '\\']).next().unwrap_or(path)
}

impl Work {
    pub(crate) fn run(self) -> Done {
        Done {
            result: self.read(),
            stop: self.stop,
        }
    }

    fn read(&self) -> Result<Read, Failure> {
        let stop = || self.stop.load(Ordering::Relaxed);
        let text = |text: &str| {
            crash::panics(text).ok_or_else(|| {
                Failure::Cannot("There is no panic of Rust in this text.".to_owned())
            })
        };
        let mut built = HashMap::new();
        let (path, crash, written) = match &self.what {
            What::Text(t) => (None, text(t)?, None),
            What::File(root, path) => {
                let mut file = open(root, path)?;
                let meta = file.metadata().map_err(|e| cannot(path, &e))?;
                let was = Stamp::of(&meta);
                let mut start = [0; 4];
                let n = file.read(&mut start).map_err(|e| cannot(path, &e))?;
                let binary = [*b"\x7fELF", *b"MDMP"].contains(&start) && n == 4;
                let read = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                    if binary {
                        let again = open(root, path)?;
                        let core = Core::open(file, again, &stop)?;
                        let find = &mut |m: &Module, n: usize| self.program(m, n, path, &mut built);
                        return core.read(find, &stop);
                    }
                    if meta.len() > MAX_TEXT as u64 {
                        return Err(Failure::Cannot(
                            "This is no core file, no minidump, and too long for the text of a \
                             panic."
                                .into(),
                        ));
                    }
                    let mut all = Vec::new();
                    file.rewind().map_err(|e| cannot(path, &e))?;
                    (file.take(MAX_TEXT as u64).read_to_end(&mut all))
                        .map_err(|e| cannot(path, &e))?;
                    crash::panics(&String::from_utf8_lossy(&all)).ok_or_else(|| {
                        Failure::Cannot(
                            "This is no core file, no minidump, and no text with a panic of Rust."
                                .into(),
                        )
                    })
                }));
                let named = |e| match e {
                    Failure::Cannot(why) => Failure::Cannot(format!("{}: {why}", name_of(path))),
                    other => other,
                };
                let crash = match read {
                    Err(_) => return Err(cannot(path, &"it is damaged")),
                    Ok(crash) => crash.map_err(named)?,
                };
                let now = std::fs::symlink_metadata(path).ok();
                if now.is_none_or(|m| Stamp::of(&m) != was) {
                    return Err(cannot(path, &"it changed while it was read"));
                }
                (Some(path.clone()), crash, meta.modified().ok())
            }
        };
        let sources = self.sources(&crash, &built, written, &stop);
        if stop() {
            return Err(Failure::Cancelled);
        }
        Ok(Read {
            path,
            crash: Arc::new(crash),
            sources: Arc::new(sources),
            program: self.program.as_ref().map(|p| p.1.clone()),
        })
    }

    /// The `n`th file that may be the one of a module: the one that was
    /// chosen, where the crash says it was, and one of its name beside the
    /// crash file.
    fn program(
        &self,
        module: &Module,
        n: usize,
        crash: &Path,
        built: &mut HashMap<String, SystemTime>,
    ) -> Option<File> {
        let named = Path::new(&module.path);
        let inside = |path: &Path| {
            let root = self.roots.iter().find(|r| path.starts_with(r))?;
            open(root, path).ok()
        };
        let chosen = || {
            let (root, path) = self.program.as_ref()?;
            open(root, path).ok()
        };
        let beside = || {
            let file = crash.with_file_name(last(&module.path));
            (file != crash && file != named).then(|| inside(&file))?
        };
        let all = [
            chosen(),
            inside(named).or_else(|| library(named).map(|f| f.0)),
            beside(),
        ];
        let file = all.into_iter().flatten().nth(n)?;
        if let Some(at) = file.metadata().ok().and_then(|m| m.modified().ok()) {
            built.insert(module.path.clone(), at);
        }
        Some(file)
    }

    /// The source files of the stacks that are in an open folder.
    fn sources(
        &self,
        crash: &Crash,
        built: &HashMap<String, SystemTime>,
        written: Option<SystemTime>,
        stop: &dyn Fn() -> bool,
    ) -> HashMap<String, Source> {
        let mut out: HashMap<String, Option<Source>> = HashMap::new();
        for frame in crash.threads.iter().flat_map(|t| &t.frames) {
            let Some((name, _)) = &frame.source else {
                continue;
            };
            if out.contains_key(name) {
                continue;
            }
            if stop() {
                break;
            }
            let when = match frame.module.and_then(|m| crash.modules.get(m)) {
                Some(module) => built.get(&module.path).copied(),
                None => written,
            };
            let found = self.source(name).map(|(path, by_end)| {
                let changed = std::fs::metadata(&path).and_then(|m| m.modified()).ok();
                Source {
                    newer: changed
                        .zip(when)
                        .is_some_and(|(changed, when)| changed > when),
                    path,
                    by_end,
                }
            });
            out.insert(name.clone(), found);
        }
        (out.into_iter())
            .filter_map(|(name, source)| Some((name, source?)))
            .collect()
    }

    fn source(&self, name: &str) -> Option<(PathBuf, bool)> {
        let name = name.replace('\\', "/");
        let path = Path::new(&name);
        let file = |root: &Path, rel: &Path| {
            let whole = root.join(rel);
            let meta = std::fs::symlink_metadata(&whole).ok()?;
            meta.is_file().then_some(whole)
        };
        for root in &self.roots {
            if let Ok(rel) = path.strip_prefix(root)
                && !rel.components().any(|c| c == Component::ParentDir)
                && let Some(found) = file(root, rel)
            {
                return Some((found, false));
            }
        }
        // Of the compiler and its library, not of a person's folder.
        if name.starts_with("/rustc/") {
            return None;
        }
        let parts: Vec<&str> = (name.split('/'))
            .filter(|p| !["", "."].contains(p))
            .collect();
        if parts.contains(&"..") || parts.iter().any(|p| p.contains(':')) && cfg!(windows) {
            return None;
        }
        let relative = !name.starts_with('/') && !name.contains(':');
        for from in 0..parts.len() {
            let end = &parts[from..];
            for root in &self.roots {
                let rel: PathBuf = end.iter().collect();
                // A name alone says too little, unless it is the whole path.
                if (end.len() > 1 || relative && from == 0)
                    && let Some(found) = file(root, &rel)
                {
                    return Some((found, !(relative && from == 0)));
                }
                let of_root = root.file_name().is_some_and(|n| n.to_str() == Some(end[0]));
                if end.len() > 1 && of_root {
                    let rel: PathBuf = end[1..].iter().collect();
                    if let Some(found) = file(root, &rel) {
                        return Some((found, true));
                    }
                }
            }
        }
        None
    }
}

/// Empty while the extension is off.
#[derive(Debug, Default)]
pub(crate) struct Lab {
    on: bool,
    shown: Option<Read>,
    running: Option<(JobId, String, Arc<AtomicBool>)>,
    failed: Option<String>,
}

fn view() -> Presentation {
    Presentation::View(ViewDescriptor {
        id: VIEW.into(),
        title: "Crash Lab".into(),
        icon: None,
        default_dock: Dock::Right,
        when: Vec::new(),
        content: ViewContent::BuiltIn,
        refresh_on: Vec::new(),
        badge: None,
        origin: Origin::BuiltIn,
    })
}

impl Ide {
    pub fn crash_lab_on(&self) -> bool {
        self.crash_lab.on
    }

    /// Register the window and the commands while the extension is on, and
    /// forget what was read when it goes.
    pub(crate) fn crash_lab_sync(&mut self) {
        let want = (self.extensions.records().iter()).any(|r| r.id == EXTENSION && r.is_enabled());
        if want == self.crash_lab.on {
            return;
        }
        self.close_crash();
        self.crash_lab.on = want;
        if want {
            let all = COMMANDS.map(|(id, title)| {
                CommandDescriptor::frontend(COMMAND_OWNER, id, title, "View", &[])
            });
            for err in self.register_commands(all) {
                debug_assert!(false, "Crash Lab command: {err}");
            }
            if let Err(err) = self.register_presentation(view()) {
                debug_assert!(false, "Crash Lab view: {err}");
            }
        } else {
            self.unregister_first_party_presentation(VIEW);
            for (id, _) in COMMANDS {
                self.unregister_command(id, &CommandSource::Frontend(COMMAND_OWNER.into()));
            }
        }
    }

    /// Read a core file, a minidump or a file with the text of a panic. It
    /// takes the place of the one before.
    ///
    /// # Errors
    ///
    /// Why it is not read.
    pub fn show_crash(&mut self, path: &Path) -> Result<(), String> {
        let (root, path) = self.crash_path(path)?;
        self.start_crash(What::File(root, path), None)
    }

    /// Read the text of a panic.
    ///
    /// # Errors
    ///
    /// Why it is not read.
    pub fn show_crash_text(&mut self, text: String) -> Result<(), String> {
        if !self.crash_lab.on {
            return Err("Crash Lab is off.".into());
        }
        if text.len() > MAX_TEXT {
            return Err("The text is longer than 4 MiB.".into());
        }
        self.start_crash(What::Text(text), None)
    }

    /// Read the crash that is shown again, with a program that it may belong
    /// to.
    ///
    /// # Errors
    ///
    /// Why it is not read.
    pub fn choose_crash_program(&mut self, program: &Path) -> Result<(), String> {
        let shown = self.crash_lab.shown.as_ref().ok_or("No crash is shown.")?;
        let path = (shown.path.clone()).ok_or("The text of a panic needs no program.")?;
        let (root, path) = self.crash_path(&path)?;
        let program = self.crash_path(program)?;
        self.start_crash(What::File(root, path), Some(program))
    }

    fn crash_path(&self, path: &Path) -> Result<(PathBuf, PathBuf), String> {
        if !self.crash_lab.on {
            return Err("Crash Lab is off.".into());
        }
        if path.components().any(|c| c == Component::ParentDir) {
            return Err("The path must not contain `..`.".into());
        }
        let (root, path) = self
            .owner_root_respelled(path)
            .map(|(w, p)| (w.root().to_path_buf(), p))
            .ok_or("The file is outside the open folders.")?;
        let request = crate::access::Request::new(crate::artifacts::INSPECT_ACCESS).at(&path);
        self.check(&crate::access::user(), request)
            .map_err(|e| crate::access::reason(&e))?;
        Ok((root, path))
    }

    fn start_crash(
        &mut self,
        what: What,
        program: Option<(PathBuf, PathBuf)>,
    ) -> Result<(), String> {
        self.cancel_crash();
        let roots: Vec<PathBuf> = (self.roots().iter())
            .map(|w| w.root().to_path_buf())
            .filter(|root| self.crash_path(root).is_ok())
            .collect();
        let name = match &what {
            What::File(_, path) => name_of(path),
            What::Text(_) => "the text".into(),
        };
        let stop = Arc::new(AtomicBool::new(false));
        let work = Work {
            what,
            roots,
            program,
            stop: Arc::clone(&stop),
        };
        let job = (self.background.submit(Job::Crash(Box::new(work))))
            .map_err(|_| "Sorite is busy. Try again in a moment.")?;
        self.jobs.insert(job, super::PendingJob::Crash);
        self.crash_lab.running = Some((job, name, stop));
        self.crash_lab.failed = None;
        Ok(())
    }

    /// Stop reading. What was shown before stays.
    pub fn cancel_crash(&mut self) {
        if let Some((job, _, stop)) = self.crash_lab.running.take() {
            stop.store(true, Ordering::Relaxed);
            self.background.cancel(job);
        }
    }

    /// Forget the crash that is shown.
    pub fn close_crash(&mut self) {
        self.cancel_crash();
        self.crash_lab = Lab {
            on: self.crash_lab.on,
            ..Lab::default()
        };
    }

    /// The crash that is shown.
    pub fn crash(&self) -> Option<&Read> {
        self.crash_lab.shown.as_ref()
    }

    /// What is read at this moment.
    pub fn crash_reading(&self) -> Option<&str> {
        let (_, name, _) = self.crash_lab.running.as_ref()?;
        Some(name)
    }

    /// Why the last file could not be read.
    pub fn crash_failure(&self) -> Option<&str> {
        self.crash_lab.failed.as_deref()
    }

    pub(super) fn finish_crash(&mut self, outcome: Outcome) {
        let Outcome::Crash(done) = outcome else {
            // Stopped before it began.
            return;
        };
        let state = &mut self.crash_lab;
        // Given up, or another one was asked for since.
        if !(state.running.as_ref()).is_some_and(|r| Arc::ptr_eq(&r.2, &done.stop)) {
            return;
        }
        state.running = None;
        match done.result {
            Ok(read) => state.shown = Some(read),
            Err(Failure::Cancelled) => {}
            Err(Failure::Cannot(why)) => state.failed = Some(why),
        }
    }

    /// Permissions or folders changed: forget what may no longer be read.
    pub(crate) fn recheck_crash(&mut self) {
        let path = self.crash_lab.shown.as_ref().and_then(|s| s.path.clone());
        if path.is_some_and(|path| self.crash_path(&path).is_err()) {
            self.close_crash();
        }
    }
}
