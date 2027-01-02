//! Memory Layout (`sorite.memory-layout`, P4E-056): the host's side. How the
//! types of a program lie in memory is read by
//! `ide_artifacts_native::layout` on a background lane, from what the
//! compiler wrote into the program. Here is which file is looked at, which
//! type of it, and what it is compared with.
//!
//! Nothing is read until a person asks, and nothing of the file is run. One
//! file is kept, with at most one comparison, until it is closed.

use std::collections::HashMap;
use std::fs::File;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use ide_artifacts_native::layout::{self, Change, Detail, Layouts, Place};
use ide_artifacts_native::size::Failure;
use ide_contracts::Origin;

use super::Ide;
use super::binary_explorer::Stamp;
use crate::background::{Job, JobId, Outcome};
use crate::commands::{CommandDescriptor, CommandSource};
use crate::presentation::{Dock, Presentation, ViewContent, ViewDescriptor};
use crate::workspace_fs::WorkspaceFs;

/// What the window shows.
pub use ide_artifacts_native::layout as tools;

pub const EXTENSION: &str = "sorite.memory-layout";
const COMMAND_OWNER: &str = EXTENSION;
/// The tool window.
pub const VIEW: &str = "sorite.memory-layout.types";
/// Asks for a program and lists its types.
pub const SHOW: &str = "sorite.memory-layout.show";
/// Shows the type whose name is at the caret.
pub const AT_CARET: &str = "sorite.memory-layout.at-caret";
/// Reads the program again and compares it with what it was.
pub const AGAIN: &str = "sorite.memory-layout.again";
const COMMANDS: [(&str, &str); 3] = [
    (SHOW, "Show Memory Layouts of a Program"),
    (AT_CARET, "Show Memory Layout of the Type at the Caret"),
    (AGAIN, "Read the Program Again and Compare Layouts"),
];
/// How often a file that is shown is looked at for a new build.
pub const LOOK: Duration = Duration::from_secs(2);
/// Types whose fields are kept, to compare them with the next build.
const KEPT: usize = 256;

fn stamp(path: &Path) -> Option<Stamp> {
    let meta = std::fs::symlink_metadata(path).ok()?;
    meta.is_file().then(|| Stamp::of(&meta))
}

/// A program and the types that were read of it.
#[derive(Debug, Clone)]
pub struct Read {
    pub path: PathBuf,
    pub stamp: Stamp,
    /// Where they were read: the program, or on macOS the file beside it.
    pub from: PathBuf,
    /// What that one was.
    pub from_stamp: Stamp,
    pub layouts: Arc<Layouts>,
}

/// What the program that is shown is compared with.
#[derive(Debug, Clone)]
pub struct Compared {
    /// The older one.
    pub with: Read,
    /// It is the same file, as it was before. Its fields can no longer be
    /// read: only those that were looked at are known.
    pub before: bool,
    pub changes: Arc<Vec<Change>>,
}

/// A type that is looked at, by its place in the lists of the program that
/// is shown and of the one it is compared with.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Pick {
    pub new: Option<usize>,
    pub old: Option<usize>,
}

/// What is known of the type that is looked at.
#[derive(Debug, Clone)]
pub struct Shown {
    pub pick: Pick,
    pub new: Option<Arc<Detail>>,
    /// As it was, or is in the other program.
    pub old: Option<Arc<Detail>>,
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

enum Task {
    Types {
        root: PathBuf,
        path: PathBuf,
        want: Want,
    },
    /// The fields of one type, and of the one it is compared with.
    Fields {
        pick: Pick,
        new: Option<(PathBuf, Read, Place)>,
        old: Option<(PathBuf, Read, Place)>,
    },
}

pub(crate) struct Work {
    task: Task,
    stop: Arc<AtomicBool>,
}

impl std::fmt::Debug for Work {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match &self.task {
            Task::Types { path, .. } => write!(f, "Types({})", path.display()),
            Task::Fields { pick, .. } => write!(f, "Fields({pick:?})"),
        }
    }
}

enum Answer {
    Types(Box<(Read, Option<Compared>)>),
    Fields(Shown),
}

pub(crate) struct Done {
    stop: Arc<AtomicBool>,
    result: Result<Answer, Failure>,
}

fn cannot(path: &Path, why: &dyn std::fmt::Display) -> Failure {
    Failure::Cannot(format!("{} cannot be read: {why}.", name_of(path)))
}

/// Open `path` inside `root`, without following a link out of it.
fn open(root: &Path, path: &Path) -> Result<(File, Stamp), Failure> {
    let files = WorkspaceFs::open(root).map_err(|e| cannot(path, &e))?;
    let rel = files.relative(path).map_err(|e| cannot(path, &e))?;
    let file = files.open_regular(&rel).map_err(|e| cannot(path, &e))?;
    let meta = file.metadata().map_err(|e| cannot(path, &e))?;
    Ok((file, Stamp::of(&meta)))
}

/// Run a reader over a file whose tables are not trusted: its damage is an
/// answer, and so is a linker that writes it at this moment.
fn guarded<T>(
    path: &Path,
    was: Stamp,
    read: impl FnOnce() -> Result<T, Failure>,
) -> Result<T, Failure> {
    let read = std::panic::catch_unwind(std::panic::AssertUnwindSafe(read))
        .map_err(|_| cannot(path, &"its debug information is damaged"))?;
    match read {
        Err(Failure::Cancelled) => Err(Failure::Cancelled),
        _ if stamp(path) != Some(was) => Err(cannot(path, &"it changed while it was read")),
        other => other,
    }
}

/// Where the debug information of a program on macOS is.
fn beside(path: &Path) -> Option<PathBuf> {
    let name = path.file_name()?;
    let mut folder = name.to_os_string();
    folder.push(".dSYM");
    let inside = path.with_file_name(folder);
    let file = inside.join("Contents/Resources/DWARF").join(name);
    stamp(&file).map(|_| file)
}

impl Work {
    pub(crate) fn run(self) -> Done {
        let result = match &self.task {
            Task::Types { root, path, want } => {
                let read = self.types(root, path, want);
                read.map(|r| Answer::Types(Box::new(r)))
            }
            Task::Fields { pick, new, old } => self.fields(*pick, new, old).map(Answer::Fields),
        };
        Done {
            stop: self.stop,
            result,
        }
    }

    fn types(
        &self,
        root: &Path,
        path: &Path,
        want: &Want,
    ) -> Result<(Read, Option<Compared>), Failure> {
        let stop = || self.stop.load(Ordering::Relaxed);
        let (program, was) = open(root, path)?;
        let (from, from_stamp, file) = match beside(path) {
            None => (path.to_path_buf(), was, program),
            Some(other) => {
                let (file, other_was) = open(root, &other)?;
                let same = guarded(&other, other_was, || layout::same_build(&program, &file))?;
                if !same {
                    return Err(Failure::Cannot(format!(
                        "{}.dSYM belongs to another build of it. Make it again with dsymutil.",
                        name_of(path)
                    )));
                }
                (other, other_was, file)
            }
        };
        let named = |e| match e {
            Failure::Cannot(why) => Failure::Cannot(format!("{}: {why}", name_of(path))),
            other => other,
        };
        let layouts = guarded(&from, from_stamp, || {
            layout::index(file, &stop).map_err(named)
        })?;
        let read = Read {
            path: path.to_path_buf(),
            stamp: was,
            from,
            from_stamp,
            layouts: Arc::new(layouts),
        };
        let compared = |old: &Read, new: &Read, before| Compared {
            with: old.clone(),
            before,
            changes: Arc::new(layout::compare(&old.layouts, &new.layouts)),
        };
        let out = match want {
            Want::Show => (read, None),
            Want::Since(old) => {
                let compared = compared(old, &read, true);
                (read, Some(compared))
            }
            Want::Against(shown) => {
                let compared = compared(&read, shown, false);
                (shown.clone(), Some(compared))
            }
        };
        match stop() {
            true => Err(Failure::Cancelled),
            false => Ok(out),
        }
    }

    fn fields(
        &self,
        pick: Pick,
        new: &Option<(PathBuf, Read, Place)>,
        old: &Option<(PathBuf, Read, Place)>,
    ) -> Result<Shown, Failure> {
        let stop = || self.stop.load(Ordering::Relaxed);
        let read = |of: &Option<(PathBuf, Read, Place)>| {
            let Some((root, read, place)) = of else {
                return Ok(None);
            };
            let (file, now) = open(root, &read.from)?;
            if now != read.from_stamp {
                return Err(Failure::Cannot(format!(
                    "{} was built again since. Read it again first.",
                    name_of(&read.path)
                )));
            }
            let mut all = guarded(&read.from, now, || layout::details(file, &[*place], &stop))?;
            Ok(all.pop().map(Arc::new))
        };
        let (new, old) = (read(new)?, read(old)?);
        Ok(Shown { pick, new, old })
    }
}

fn name_of(path: &Path) -> String {
    let name = path.file_name().unwrap_or(path.as_os_str());
    name.to_string_lossy().into_owned()
}

/// The name of a type without what it is in and without its arguments:
/// `Pair` of `shop::Pair<u8, shop::Tea>`.
pub fn own_name(name: &str) -> &str {
    let end = name.find('<').filter(|at| *at > 0).unwrap_or(name.len());
    let name = &name[..end];
    name.rsplit("::").next().unwrap_or(name)
}

/// Empty while the extension is off.
#[derive(Debug, Default)]
pub(crate) struct Laying {
    on: bool,
    shown: Option<Read>,
    compared: Option<Compared>,
    /// What was looked at in the program that is shown.
    known: HashMap<Place, Arc<Detail>>,
    /// And in the build before.
    known_before: HashMap<Place, Arc<Detail>>,
    picked: Option<Shown>,
    running: Option<(JobId, PathBuf, Arc<AtomicBool>)>,
    looking: Option<(JobId, Pick, Arc<AtomicBool>)>,
    failed: Option<String>,
    looked: Option<Instant>,
    outdated: bool,
}

fn view() -> Presentation {
    Presentation::View(ViewDescriptor {
        id: VIEW.into(),
        title: "Memory Layout".into(),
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
    pub fn memory_layout_on(&self) -> bool {
        self.memory_layout.on
    }

    /// Register the window and the commands while the extension is on, and
    /// forget what was read when it goes.
    pub(crate) fn memory_layout_sync(&mut self) {
        let want = (self.extensions.records().iter()).any(|r| r.id == EXTENSION && r.is_enabled());
        if want == self.memory_layout.on {
            return;
        }
        self.close_layouts();
        self.memory_layout.on = want;
        if want {
            let all = COMMANDS.map(|(id, title)| {
                CommandDescriptor::frontend(COMMAND_OWNER, id, title, "View", &[])
            });
            for err in self.register_commands(all) {
                debug_assert!(false, "Memory Layout command: {err}");
            }
            if let Err(err) = self.register_presentation(view()) {
                debug_assert!(false, "Memory Layout view: {err}");
            }
        } else {
            self.unregister_first_party_presentation(VIEW);
            for (id, _) in COMMANDS {
                self.unregister_command(id, &CommandSource::Frontend(COMMAND_OWNER.into()));
            }
        }
    }

    /// Read the types of the program at `path`. It takes the place of the
    /// one before.
    ///
    /// # Errors
    ///
    /// Why it is not read.
    pub fn show_layouts(&mut self, path: &Path) -> Result<(), String> {
        let (root, path) = self.layout_path(path)?;
        self.start_layouts(root, path, Want::Show)
    }

    /// Read the program that is shown again. When it was built since, what
    /// it was is compared with what it is.
    ///
    /// # Errors
    ///
    /// Why it is not read.
    pub fn show_layouts_again(&mut self) -> Result<(), String> {
        let shown = self.memory_layout.shown.clone();
        let shown = shown.ok_or("No program is shown yet.")?;
        let (root, path) = self.layout_path(&shown.path)?;
        if stamp(&path) == Some(shown.stamp) && stamp(&shown.from) == Some(shown.from_stamp) {
            return Err(format!("{} was not built since.", name_of(&path)));
        }
        self.start_layouts(root, path, Want::Since(shown))
    }

    /// Compare the program that is shown with an older one, or with one for
    /// another system.
    ///
    /// # Errors
    ///
    /// Why it is not read.
    pub fn compare_layouts(&mut self, with: &Path) -> Result<(), String> {
        let shown = self.memory_layout.shown.clone();
        let shown = shown.ok_or("No program is shown yet.")?;
        let (root, path) = self.layout_path(with)?;
        if path == shown.path {
            return Err("This is the program that is shown. Choose another one.".into());
        }
        self.start_layouts(root, path, Want::Against(shown))
    }

    fn layout_path(&self, path: &Path) -> Result<(PathBuf, PathBuf), String> {
        if !self.memory_layout.on {
            return Err("Memory Layout is off.".into());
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

    fn submit_layout(&mut self, task: Task) -> Result<(JobId, Arc<AtomicBool>), String> {
        let stop = Arc::new(AtomicBool::new(false));
        let work = Work {
            task,
            stop: Arc::clone(&stop),
        };
        let job = (self.background.submit(Job::Layout(Box::new(work))))
            .map_err(|_| "Sorite is busy. Try again in a moment.")?;
        self.jobs.insert(job, super::PendingJob::Layout);
        Ok((job, stop))
    }

    fn start_layouts(&mut self, root: PathBuf, path: PathBuf, want: Want) -> Result<(), String> {
        self.cancel_layouts();
        let task = Task::Types {
            root,
            path: path.clone(),
            want,
        };
        let (job, stop) = self.submit_layout(task)?;
        self.memory_layout.running = Some((job, path, stop));
        self.memory_layout.failed = None;
        Ok(())
    }

    /// Look at the fields of a type. They arrive a moment later.
    ///
    /// # Errors
    ///
    /// Why they are not read.
    pub fn pick_layout(&mut self, pick: Pick) -> Result<(), String> {
        let state = &self.memory_layout;
        let shown = state.shown.as_ref().ok_or("No program is shown yet.")?;
        if (state.picked.as_ref().map(|p| p.pick)).or(state.looking.as_ref().map(|l| l.1))
            == Some(pick)
            && state.looking.as_ref().is_none_or(|l| l.1 == pick)
        {
            return Ok(());
        }
        let place = |read: &Read, n: usize| Some(read.layouts.types.get(n)?.place);
        let new = pick.new.and_then(|n| place(shown, n));
        let before = state.compared.as_ref().is_some_and(|c| c.before);
        let old = (state.compared.as_ref().zip(pick.old))
            .and_then(|(c, n)| Some((c.with.clone(), place(&c.with, n)?)));
        let known = Shown {
            pick,
            new: new.and_then(|p| state.known.get(&p).cloned()),
            old: (old.as_ref().filter(|_| before))
                .and_then(|(_, p)| state.known_before.get(p).cloned()),
        };
        let old = old.filter(|_| !before);
        let have = (new.is_none() || known.new.is_some()) && old.is_none();
        let task = match have {
            true => None,
            false => {
                let with_root = |(read, place): (Read, Place)| {
                    let (root, _) = self.layout_path(&read.path)?;
                    Ok::<_, String>((root, read, place))
                };
                Some(Task::Fields {
                    pick,
                    new: new.map(|p| (shown.clone(), p)).map(with_root).transpose()?,
                    old: old.map(with_root).transpose()?,
                })
            }
        };
        self.stop_looking();
        self.memory_layout.picked = Some(known);
        if let Some(task) = task {
            let (job, stop) = self.submit_layout(task)?;
            self.memory_layout.looking = Some((job, pick, stop));
        }
        Ok(())
    }

    /// The types of the program that is shown which are called `name`.
    pub fn layouts_named(&self, name: &str) -> Vec<usize> {
        let Some(shown) = &self.memory_layout.shown else {
            return Vec::new();
        };
        let all = shown.layouts.types.iter().enumerate();
        all.filter(|(_, t)| own_name(&t.name) == name)
            .map(|(n, _)| n)
            .collect()
    }

    fn stop_looking(&mut self) {
        if let Some((job, _, stop)) = self.memory_layout.looking.take() {
            stop.store(true, Ordering::Relaxed);
            self.background.cancel(job);
        }
    }

    /// Stop reading. What was shown before stays.
    pub fn cancel_layouts(&mut self) {
        if let Some((job, _, stop)) = self.memory_layout.running.take() {
            stop.store(true, Ordering::Relaxed);
            self.background.cancel(job);
        }
    }

    /// Forget the program that is shown.
    pub fn close_layouts(&mut self) {
        self.cancel_layouts();
        self.stop_looking();
        self.memory_layout = Laying {
            on: self.memory_layout.on,
            ..Laying::default()
        };
    }

    pub fn forget_layout_comparison(&mut self) {
        self.stop_looking();
        let state = &mut self.memory_layout;
        state.compared = None;
        state.known_before = HashMap::new();
        // The type stays, without what it was.
        state.picked = (state.picked.take()).filter(|p| p.new.is_some());
        if let Some(picked) = &mut state.picked {
            (picked.pick.old, picked.old) = (None, None);
        }
    }

    /// The program that is shown.
    pub fn layouts(&self) -> Option<&Read> {
        self.memory_layout.shown.as_ref()
    }

    pub fn layout_comparison(&self) -> Option<&Compared> {
        self.memory_layout.compared.as_ref()
    }

    /// The type that is looked at.
    pub fn picked_layout(&self) -> Option<&Shown> {
        self.memory_layout.picked.as_ref()
    }

    /// Whether the fields of that type are read at this moment.
    pub fn picking_layout(&self) -> bool {
        self.memory_layout.looking.is_some()
    }

    /// The program that is read at this moment.
    pub fn layouts_reading(&self) -> Option<&Path> {
        let (_, path, _) = self.memory_layout.running.as_ref()?;
        Some(path)
    }

    /// Why the last file could not be read.
    pub fn layout_failure(&self) -> Option<&str> {
        self.memory_layout.failed.as_deref()
    }

    /// Whether the program that is shown is another one by now. Looks at
    /// most every 2 seconds, and only while the window asks.
    pub fn layouts_outdated(&mut self, now: Instant) -> bool {
        let state = &mut self.memory_layout;
        let Some(shown) = &state.shown else {
            return false;
        };
        if (state.looked).is_none_or(|at| now.saturating_duration_since(at) >= LOOK) {
            state.looked = Some(now);
            state.outdated = stamp(&shown.path) != Some(shown.stamp)
                || stamp(&shown.from) != Some(shown.from_stamp);
        }
        state.outdated
    }

    pub(super) fn finish_layout(&mut self, outcome: Outcome) {
        let Outcome::Layout(done) = outcome else {
            // Stopped before it began.
            return;
        };
        let state = &mut self.memory_layout;
        // Given up, or another one was asked for since.
        let of_types = (state.running.as_ref()).is_some_and(|r| Arc::ptr_eq(&r.2, &done.stop));
        let of_fields = (state.looking.as_ref()).is_some_and(|l| Arc::ptr_eq(&l.2, &done.stop));
        if of_types {
            state.running = None;
        } else if of_fields {
            state.looking = None;
        } else {
            return;
        }
        match done.result {
            Ok(Answer::Types(read)) => {
                let (read, compared) = *read;
                self.stop_looking();
                let state = &mut self.memory_layout;
                let since = compared.as_ref().is_some_and(|c| c.before);
                let known = std::mem::take(&mut state.known);
                match &compared {
                    // What was looked at is what it was.
                    Some(c) if c.before => state.known_before = known,
                    Some(_) => (state.known, state.known_before) = (known, HashMap::new()),
                    None => state.known_before = HashMap::new(),
                }
                // The same type is looked at again in a new build.
                let again = (state.picked.take().filter(|_| since))
                    .and_then(|p| Some((p.pick.new?, compared.as_ref()?)))
                    .and_then(|(old, c)| {
                        let name = &c.with.layouts.types.get(old)?.name;
                        let new = (read.layouts.types.iter()).position(|t| t.name == *name);
                        let old = Some(old);
                        Some(Pick { new, old })
                    });
                state.shown = Some(read);
                state.compared = compared;
                (state.looked, state.outdated) = (None, false);
                if let Some(Err(why)) = again.map(|pick| self.pick_layout(pick)) {
                    self.memory_layout.failed = Some(why);
                }
            }
            Ok(Answer::Fields(found)) => {
                let Some(shown) = &state.shown else {
                    return;
                };
                let place = found.pick.new.and_then(|n| shown.layouts.types.get(n));
                if let (Some(of), Some(detail)) = (place, &found.new) {
                    if state.known.len() >= KEPT {
                        state.known.clear();
                    }
                    state.known.insert(of.place, Arc::clone(detail));
                }
                let before = state.picked.take().and_then(|p| p.old);
                state.picked = Some(Shown {
                    old: found.old.clone().or(before),
                    ..found
                });
            }
            Err(Failure::Cancelled) => {}
            Err(Failure::Cannot(why)) => state.failed = Some(why),
        }
    }

    /// Permissions or folders changed: forget what may no longer be read.
    pub(crate) fn recheck_layouts(&mut self) {
        let state = &self.memory_layout;
        let Some(path) = state.shown.as_ref().map(|s| s.path.clone()) else {
            return;
        };
        let with = state.compared.as_ref().map(|c| c.with.path.clone());
        if self.layout_path(&path).is_err() {
            self.close_layouts();
        } else if with.is_some_and(|with| self.layout_path(&with).is_err()) {
            self.forget_layout_comparison();
        }
    }
}
