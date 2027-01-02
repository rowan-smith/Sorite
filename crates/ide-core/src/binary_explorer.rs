//! Binary Explorer (`sorite.binary-explorer`, P4E-012): the host's side.
//! What a program spends its bytes on is read by `ide_artifacts_native::size`
//! on a background lane. Here is which file is looked at, what it was before
//! it was built again, and what it is compared with.
//!
//! Nothing is read until a person asks, and nothing of the file is run. One
//! file is kept, with at most one comparison, until it is closed.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant, SystemTime};

use ide_artifacts_native::size::{self, Difference, Failure, Sizes};
use ide_contracts::Origin;

use super::Ide;
use crate::background::{Job, JobId, Outcome};
use crate::commands::{CommandDescriptor, CommandSource};
use crate::presentation::{Dock, Presentation, ViewContent, ViewDescriptor};
use crate::workspace_fs::WorkspaceFs;

/// What the window shows.
pub use ide_artifacts_native::size as tools;

pub const EXTENSION: &str = "sorite.binary-explorer";
const COMMAND_OWNER: &str = EXTENSION;
/// The tool window.
pub const VIEW: &str = "sorite.binary-explorer.sizes";
/// Asks for a file and shows what makes it large.
pub const SHOW: &str = "sorite.binary-explorer.show";
/// Reads the file again and compares it with what it was.
pub const AGAIN: &str = "sorite.binary-explorer.again";
const COMMANDS: [(&str, &str); 2] = [
    (SHOW, "Explore a Binary's Size"),
    (AGAIN, "Read the Binary Again and Compare"),
];
/// How often a file that is shown is looked at for a new build.
pub const LOOK: Duration = Duration::from_secs(2);

/// What a file was when it was read.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Stamp {
    pub len: u64,
    pub modified: Option<SystemTime>,
}

impl Stamp {
    pub(crate) fn of(meta: &std::fs::Metadata) -> Self {
        Self {
            len: meta.len(),
            modified: meta.modified().ok(),
        }
    }
}

fn stamp(path: &Path) -> Option<Stamp> {
    let meta = std::fs::symlink_metadata(path).ok()?;
    meta.is_file().then(|| Stamp::of(&meta))
}

/// A file and what was read of it.
#[derive(Debug, Clone)]
pub struct Read {
    pub path: PathBuf,
    pub stamp: Stamp,
    pub sizes: Arc<Sizes>,
}

/// What the file that is shown is compared with.
#[derive(Debug, Clone)]
pub struct Compared {
    /// The older one.
    pub with: PathBuf,
    /// When that one was built.
    pub built: Option<SystemTime>,
    /// It is the same file, as it was before.
    pub before: bool,
    pub difference: Arc<Difference>,
}

/// What to do with a file that is read.
#[derive(Debug, Clone)]
enum Want {
    Show,
    /// Show it, compared with this.
    Since(Read),
    /// Compare this with it.
    Against(Read),
}

pub(crate) struct Work {
    root: PathBuf,
    path: PathBuf,
    want: Want,
    stop: Arc<AtomicBool>,
}

impl std::fmt::Debug for Work {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Work({})", self.path.display())
    }
}

pub(crate) struct Done {
    stop: Arc<AtomicBool>,
    result: Result<(Read, Option<Compared>), Failure>,
}

impl Work {
    pub(crate) fn run(self) -> Done {
        let result = self.read();
        Done {
            stop: self.stop,
            result,
        }
    }

    fn read(&self) -> Result<(Read, Option<Compared>), Failure> {
        let stop = || self.stop.load(Ordering::Relaxed);
        let cannot = |e: &dyn std::fmt::Display| {
            Failure::Cannot(format!("{} cannot be read: {e}.", name_of(&self.path)))
        };
        let files = WorkspaceFs::open(&self.root).map_err(|e| cannot(&e))?;
        let rel = files.relative(&self.path).map_err(|e| cannot(&e))?;
        let file = files.open_regular(&rel).map_err(|e| cannot(&e))?;
        let meta = file.metadata().map_err(|e| cannot(&e))?;
        let was = Stamp::of(&meta);
        // What the file says is not trusted, and its readers are not ours.
        let read = std::panic::AssertUnwindSafe(|| size::sizes(file, &stop));
        let sizes = std::panic::catch_unwind(read)
            .map_err(|_| cannot(&"its tables are damaged"))?
            .map_err(|e| match e {
                // A linker may be writing it at this moment.
                Failure::Cannot(_) if stamp(&self.path) != Some(was) => {
                    cannot(&"it changed while it was read")
                }
                other => other,
            })?;
        if stamp(&self.path) != Some(was) {
            return Err(cannot(&"it changed while it was read"));
        }
        let read = Read {
            path: self.path.clone(),
            stamp: was,
            sizes: Arc::new(sizes),
        };
        if stop() {
            return Err(Failure::Cancelled);
        }
        let compared = |old: &Read, new: &Read, before| Compared {
            with: old.path.clone(),
            built: old.stamp.modified,
            before,
            difference: Arc::new(size::compare(&old.sizes, &new.sizes)),
        };
        Ok(match &self.want {
            Want::Show => (read, None),
            Want::Since(old) => {
                let compared = compared(old, &read, true);
                (read, Some(compared))
            }
            Want::Against(shown) => {
                let compared = compared(&read, shown, false);
                (shown.clone(), Some(compared))
            }
        })
    }
}

fn name_of(path: &Path) -> String {
    let name = path.file_name().unwrap_or(path.as_os_str());
    name.to_string_lossy().into_owned()
}

/// Empty while the extension is off.
#[derive(Debug, Default)]
pub(crate) struct Exploring {
    on: bool,
    shown: Option<Read>,
    compared: Option<Compared>,
    running: Option<(JobId, PathBuf, Arc<AtomicBool>)>,
    failed: Option<String>,
    looked: Option<Instant>,
    outdated: bool,
}

fn view() -> Presentation {
    Presentation::View(ViewDescriptor {
        id: VIEW.into(),
        title: "Binary Explorer".into(),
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
    pub fn binary_explorer_on(&self) -> bool {
        self.binary_explorer.on
    }

    /// Register the window and the commands while the extension is on, and
    /// forget what was read when it goes.
    pub(crate) fn binary_explorer_sync(&mut self) {
        let want = (self.extensions.records().iter()).any(|r| r.id == EXTENSION && r.is_enabled());
        if want == self.binary_explorer.on {
            return;
        }
        self.close_binary();
        self.binary_explorer.on = want;
        if want {
            let all = COMMANDS.map(|(id, title)| {
                CommandDescriptor::frontend(COMMAND_OWNER, id, title, "View", &[])
            });
            for err in self.register_commands(all) {
                debug_assert!(false, "Binary Explorer command: {err}");
            }
            if let Err(err) = self.register_presentation(view()) {
                debug_assert!(false, "Binary Explorer view: {err}");
            }
        } else {
            self.unregister_first_party_presentation(VIEW);
            for (id, _) in COMMANDS {
                self.unregister_command(id, &CommandSource::Frontend(COMMAND_OWNER.into()));
            }
        }
    }

    /// Read `path` and show what makes it large. It takes the place of the
    /// file before.
    ///
    /// # Errors
    ///
    /// Why it is not read.
    pub fn explore_binary(&mut self, path: &Path) -> Result<(), String> {
        let (root, path) = self.binary_path(path)?;
        self.start_binary(root, path, Want::Show)
    }

    /// Read the file that is shown again. When it was built since, what it
    /// was is compared with what it is.
    ///
    /// # Errors
    ///
    /// Why it is not read.
    pub fn explore_binary_again(&mut self) -> Result<(), String> {
        let shown = self.binary_explorer.shown.clone();
        let shown = shown.ok_or("No binary is shown yet.")?;
        let (root, path) = self.binary_path(&shown.path)?;
        if stamp(&path) == Some(shown.stamp) {
            return Err(format!("{} was not built since.", name_of(&path)));
        }
        self.start_binary(root, path, Want::Since(shown))
    }

    /// Compare the file that is shown with an older one.
    ///
    /// # Errors
    ///
    /// Why it is not read.
    pub fn compare_binary(&mut self, with: &Path) -> Result<(), String> {
        let shown = self.binary_explorer.shown.clone();
        let shown = shown.ok_or("No binary is shown yet.")?;
        let (root, path) = self.binary_path(with)?;
        if path == shown.path {
            return Err("This is the file that is shown. Choose another one.".into());
        }
        self.start_binary(root, path, Want::Against(shown))
    }

    fn binary_path(&self, path: &Path) -> Result<(PathBuf, PathBuf), String> {
        if !self.binary_explorer.on {
            return Err("Binary Explorer is off.".into());
        }
        let up = |c| matches!(c, std::path::Component::ParentDir);
        if path.components().any(up) {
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

    fn start_binary(&mut self, root: PathBuf, path: PathBuf, want: Want) -> Result<(), String> {
        self.cancel_binary();
        let stop = Arc::new(AtomicBool::new(false));
        let work = Work {
            root,
            path: path.clone(),
            want,
            stop: Arc::clone(&stop),
        };
        let job = (self.background.submit(Job::Binary(Box::new(work))))
            .map_err(|_| "Sorite is busy. Try again in a moment.")?;
        self.jobs.insert(job, super::PendingJob::Binary);
        self.binary_explorer.running = Some((job, path, stop));
        self.binary_explorer.failed = None;
        Ok(())
    }

    /// Stop reading. What was shown before stays.
    pub fn cancel_binary(&mut self) {
        if let Some((job, _, stop)) = self.binary_explorer.running.take() {
            stop.store(true, Ordering::Relaxed);
            self.background.cancel(job);
        }
    }

    /// Forget the file that is shown.
    pub fn close_binary(&mut self) {
        self.cancel_binary();
        self.binary_explorer = Exploring {
            on: self.binary_explorer.on,
            ..Exploring::default()
        };
    }

    pub fn forget_binary_comparison(&mut self) {
        self.binary_explorer.compared = None;
    }

    /// The file that is shown.
    pub fn binary(&self) -> Option<&Read> {
        self.binary_explorer.shown.as_ref()
    }

    pub fn binary_comparison(&self) -> Option<&Compared> {
        self.binary_explorer.compared.as_ref()
    }

    /// The file that is read at this moment.
    pub fn binary_reading(&self) -> Option<&Path> {
        let (_, path, _) = self.binary_explorer.running.as_ref()?;
        Some(path)
    }

    /// Why the last file could not be read.
    pub fn binary_failure(&self) -> Option<&str> {
        self.binary_explorer.failed.as_deref()
    }

    /// Whether the file that is shown is another one by now. Looks at most
    /// every 2 seconds, and only while the window asks.
    pub fn binary_outdated(&mut self, now: Instant) -> bool {
        let state = &mut self.binary_explorer;
        let Some(shown) = &state.shown else {
            return false;
        };
        if (state.looked).is_none_or(|at| now.saturating_duration_since(at) >= LOOK) {
            state.looked = Some(now);
            state.outdated = stamp(&shown.path) != Some(shown.stamp);
        }
        state.outdated
    }

    pub(super) fn finish_binary(&mut self, outcome: Outcome) {
        let Outcome::Binary(done) = outcome else {
            // Stopped before it began.
            return;
        };
        let state = &mut self.binary_explorer;
        // Given up, or another one was asked for since.
        if !(state.running.as_ref()).is_some_and(|(_, _, stop)| Arc::ptr_eq(stop, &done.stop)) {
            return;
        }
        state.running = None;
        match done.result {
            Ok((read, compared)) => {
                state.shown = Some(read);
                state.compared = compared;
                (state.looked, state.outdated) = (None, false);
            }
            Err(Failure::Cancelled) => {}
            Err(Failure::Cannot(why)) => state.failed = Some(why),
        }
    }

    /// Permissions or folders changed: forget what may no longer be read.
    pub(crate) fn recheck_binary(&mut self) {
        let Some(path) = self.binary_explorer.shown.as_ref().map(|s| s.path.clone()) else {
            return;
        };
        if self.binary_path(&path).is_err() {
            self.close_binary();
        }
    }
}
