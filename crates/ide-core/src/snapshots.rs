//! Snapshot Testing (`sorite.snapshot-testing`, P4E-065): the host's side.
//! It reads the snapshot files of the open folders, brings them together
//! with the tests and their last results, which the test explorer keeps,
//! and puts a new value in place of an expected one once a person has seen
//! which files change. What the files say is worked out in `ide-snapshots`.
//!
//! Nothing here runs a test or a tool, and nothing is accepted by itself.
//! Files are read only while the window asks ([`Ide::look_at_snapshots`]).

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::ops::Range;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use ide_artifacts::{
    ArtifactInput, ArtifactProvider, Budget, CancelToken, Limits, Picture, PictureDifference,
    PictureRequest,
};
use ide_contracts::Origin;
use ide_languages::testing::TestKind;
use ide_snapshots::printed::New;
use ide_snapshots::{Tool, insta, jest, names, printed, syrupy};

use super::{Ide, Job, Outcome, PendingJob};
use crate::background::JobId;
use crate::commands::{CommandDescriptor, CommandSource};
use crate::documents::DocumentId;
use crate::presentation::{Dock, Presentation, ViewContent, ViewDescriptor};
use crate::resources::{ResourceOp, ResourcePreview, Stamp, stamp};
use crate::test_explorer::{TestRunState, TestStatus};
use crate::transaction::{EditProposal, ProposalSource, TransactionId};
use crate::workspace_fs::{RelPath, WorkspaceFs};

/// What the workbench asks about snapshots.
pub use ide_artifacts::Leeway;
pub use ide_snapshots as tools;
pub use ide_vcs::diff::LineDiff;

pub const EXTENSION: &str = "sorite.snapshot-testing";
const COMMAND_OWNER: &str = EXTENSION;
/// The tool window.
pub const VIEW: &str = "sorite.snapshot-testing.snapshots";
pub const SHOW: &str = "sorite.snapshot-testing.show";
/// Shows the snapshots of the test at the caret.
pub const OF_TEST: &str = "sorite.snapshot-testing.ofTest";
const COMMANDS: [(&str, &str); 2] = [
    (SHOW, "Show Snapshots"),
    (OF_TEST, "Show Snapshots of Test at Cursor"),
];

/// Snapshot files that are read in one look, and values that are listed.
pub const MAX_FILES: usize = 5_000;
pub const MAX_ITEMS: usize = 20_000;
/// The largest snapshot file that is read, and all of them together.
pub const MAX_FILE: u64 = 4 * 1024 * 1024;
pub const MAX_READ: u64 = 128 * 1024 * 1024;
/// Folders that are looked into for files that version control ignores.
const MAX_FOLDERS: usize = 20_000;
/// The largest picture file, and the most pixels that are compared.
const MAX_PICTURE_FILE: u64 = 64 * 1024 * 1024;
const MAX_PIXELS: u64 = 16 * 1024 * 1024;
/// How often the window may ask whether files changed.
const LOOK: Duration = Duration::from_secs(2);
/// Files that are asked about then.
const MAX_LOOKED: usize = 400;

/// What a snapshot holds.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Value {
    /// There is none yet.
    None,
    Text(Arc<str>),
    Picture(PathBuf),
    /// Neither: so many bytes.
    Bytes(u64),
}

/// A value that waits for a person.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Waiting {
    pub old: Value,
    pub new: Value,
    /// The file that the tool wrote the new value to. Without one the new
    /// value follows from what the run printed.
    pub received: Option<PathBuf>,
    /// Both hold the same data, written in another way.
    pub same_data: bool,
    /// The file as it was read: the expected one, and the received one.
    basis: (Option<Stamp>, Option<Stamp>),
    /// Where the value is in a file of many.
    at: Option<Range<usize>>,
}

/// Why no test may make a snapshot any more. Neither is certain.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Lost {
    /// The file that its tests would be in is gone.
    File,
    /// Its tests are known, and none has the name.
    Name,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum State {
    /// There is a new value, and it can be accepted here.
    Waiting(Box<Waiting>),
    /// The value stands in the source itself: shown here, accepted by the
    /// tool.
    Inline(Box<Waiting>),
    /// The test failed about it, and the new value is not known.
    Unknown,
    /// The expected value is the one that the last run made. The test
    /// failed before that, and has to run again.
    Accepted,
    /// Perhaps no test makes it any more.
    Lost(Lost),
    /// Nothing is known to differ.
    Quiet,
}

/// The test that a snapshot belongs to, with what its last run says.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Of {
    pub project: String,
    pub id: String,
    pub status: TestStatus,
    /// When it ran last (seconds since 1970), and on which revision.
    pub at: Option<u64>,
    pub revision: Option<String>,
    /// Its file changed since.
    pub stale: bool,
}

/// One expected value.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Item {
    pub tool: Tool,
    /// The file that holds it, or will. For [`State::Inline`] the source.
    pub file: PathBuf,
    /// As the tool names it.
    pub name: String,
    /// The source, and the line when it is known (1-based).
    pub source: Option<(PathBuf, Option<u32>)>,
    pub test: Option<Of>,
    pub state: State,
}

impl Item {
    pub fn waiting(&self) -> Option<&Waiting> {
        match &self.state {
            State::Waiting(w) | State::Inline(w) => Some(w),
            _ => None,
        }
    }
}

/// What one look found.
#[derive(Debug, Clone, Default)]
pub struct Listing {
    /// Those to look at first, then by file and name.
    pub items: Vec<Item>,
    /// Files that were read.
    pub files: usize,
    /// What was left out, and why.
    pub notes: Vec<String>,
    /// The files of [`Item`]s that wait, as they were read.
    texts: HashMap<PathBuf, Arc<str>>,
    /// What changes when a file of it does.
    watched: Vec<(PathBuf, Option<Stamp>)>,
}

/// Two pictures and how they differ.
#[derive(Debug, Clone)]
pub struct Pictures {
    pub old: Option<Arc<Picture>>,
    pub new: Arc<Picture>,
    /// `None`: they have different sizes, or there is no old one.
    pub difference: Option<Arc<PictureDifference>>,
    pub leeway: Leeway,
}

/// Files to change, as a person sees them before.
#[derive(Debug, Clone)]
pub struct Change {
    proposal: EditProposal,
    pub steps: Vec<ResourcePreview>,
    /// Snapshots that it is about.
    pub snapshots: usize,
}

impl Change {
    pub fn title(&self) -> &str {
        &self.proposal.title
    }

    /// The first file whose whole text is written, and that text: what a
    /// comparison shows beside the file as it is.
    pub fn text(&self) -> Option<(&Path, &str)> {
        self.proposal.resources.iter().find_map(|op| match op {
            ResourceOp::Write { path, text } => Some((path.as_path(), text.as_str())),
            _ => None,
        })
    }
}

/// A test as a job needs it.
#[derive(Debug)]
struct Known {
    of: Of,
    file: Option<PathBuf>,
    /// What stands after the file or project in its id.
    tail: String,
    failed: Option<String>,
    /// Its line (1-based).
    line: Option<u32>,
}

#[derive(Debug)]
enum What {
    List {
        roots: Vec<PathBuf>,
        files: Arc<Vec<PathBuf>>,
        tests: Vec<Known>,
    },
    Pictures {
        root: PathBuf,
        old: Option<PathBuf>,
        new: PathBuf,
        leeway: Leeway,
    },
}

#[derive(Debug)]
pub(crate) struct Work {
    what: What,
    stop: Arc<AtomicBool>,
}

pub(crate) struct Done {
    stop: Arc<AtomicBool>,
    found: Found,
}

enum Found {
    List(Option<Listing>),
    Pictures(Result<Pictures, String>),
}

impl Work {
    pub(crate) fn run(self) -> Done {
        let stop = Arc::clone(&self.stop);
        let found = match self.what {
            What::List {
                roots,
                files,
                tests,
            } => {
                let reader = Reader::new(&roots, &tests, &stop);
                Found::List(reader.read(&files))
            }
            What::Pictures {
                root,
                old,
                new,
                leeway,
            } => Found::Pictures(pictures(&root, old.as_deref(), &new, leeway)),
        };
        Done { stop, found }
    }
}

/// How two values of moderate size differ, line by line. Done at once, so
/// within limits that keep a window moving.
pub fn compare_texts(old: &str, new: &str) -> Option<LineDiff> {
    let limits = ide_vcs::diff::DiffLimits {
        max_lines: 50_000,
        max_cost: 500,
        max_steps: 2_000_000,
    };
    ide_vcs::diff::diff_texts(old, new, limits, &Default::default()).ok()
}

// ---- pictures -----------------------------------------------------------------

fn pictures(
    root: &Path,
    old: Option<&Path>,
    new: &Path,
    leeway: Leeway,
) -> Result<Pictures, String> {
    let files = WorkspaceFs::open(root).map_err(|e| e.to_string())?;
    let limits = Limits {
        max_input_bytes: MAX_PICTURE_FILE,
        ..Limits::default()
    };
    let budget = Budget::new(limits, CancelToken::new(), Instant::now());
    let request = PictureRequest {
        index: 0,
        max_side: 16 * 1024,
        max_pixels: MAX_PIXELS,
    };
    let draw = |path: &Path| -> Result<Arc<Picture>, String> {
        let name = name_of(path);
        let cannot = |e: &dyn std::fmt::Display| format!("{name} cannot be drawn: {e}.");
        let rel = files.relative(path).map_err(|e| cannot(&e))?;
        let bytes = files
            .read(&rel, MAX_PICTURE_FILE as usize, &|| false)
            .map_err(|e| cannot(&e))?;
        let input = ArtifactInput::new(name.clone(), bytes);
        // What the file says is not trusted, and its readers are not ours.
        let drawn = std::panic::AssertUnwindSafe(|| {
            ide_images::ImageProvider.picture(&input, &request, &budget)
        });
        let drawn = std::panic::catch_unwind(drawn).map_err(|_| cannot(&"it is damaged"))?;
        drawn.map(Arc::new).map_err(|e| cannot(&e))
    };
    let new = draw(new)?;
    let old = old.map(draw).transpose()?;
    let difference = match &old {
        Some(old) => ide_artifacts::picture_difference_with(old, &new, &leeway, &budget)
            .map_err(|e| e.to_string())?
            .map(Arc::new),
        None => None,
    };
    Ok(Pictures {
        old,
        new,
        difference,
        leeway,
    })
}

// ---- reading ------------------------------------------------------------------

fn name_of(path: &Path) -> String {
    let name = path.file_name().unwrap_or(path.as_os_str());
    name.to_string_lossy().into_owned()
}

/// A link is never read or replaced: what it leads to is another file.
fn is_link(path: &Path) -> bool {
    std::fs::symlink_metadata(path).is_ok_and(|m| !m.is_file())
}

fn is_picture(path: &Path) -> bool {
    let known = ["png", "jpg", "jpeg", "gif", "webp", "bmp"];
    (path.extension().and_then(|e| e.to_str()))
        .is_some_and(|e| known.iter().any(|k| e.eq_ignore_ascii_case(k)))
}

/// The language of a source, as far as snapshots go.
fn language(path: &Path) -> Option<&'static str> {
    Some(match path.extension()?.to_str()? {
        "rs" => "rust",
        "cs" | "fs" | "vb" => "dotnet",
        "js" | "jsx" | "ts" | "tsx" | "mjs" | "cjs" | "mts" | "cts" => "js",
        "py" => "python",
        _ => return None,
    })
}

struct Reader<'a> {
    roots: Vec<WorkspaceFs>,
    tests: &'a [Known],
    /// Tests by their file, and those of .NET without one.
    by_file: HashMap<&'a Path, Vec<&'a Known>>,
    loose: Vec<&'a Known>,
    stop: &'a AtomicBool,
    read: u64,
    out: Listing,
    /// Files that are not read because of a limit, or could not be.
    skipped: usize,
    unread: usize,
    linked: usize,
    /// Sources that were asked for a name.
    sources: HashMap<PathBuf, Option<Arc<str>>>,
}

impl<'a> Reader<'a> {
    fn new(roots: &[PathBuf], tests: &'a [Known], stop: &'a AtomicBool) -> Self {
        let mut by_file: HashMap<&Path, Vec<&Known>> = HashMap::new();
        let mut loose = Vec::new();
        for test in tests {
            match &test.file {
                Some(file) => by_file.entry(file).or_default().push(test),
                None => loose.push(test),
            }
        }
        Self {
            roots: (roots.iter())
                .filter_map(|r| WorkspaceFs::open(r).ok())
                .collect(),
            tests,
            by_file,
            loose,
            stop,
            read: 0,
            out: Listing::default(),
            skipped: 0,
            unread: 0,
            linked: 0,
            sources: HashMap::new(),
        }
    }

    fn place(&self, path: &Path) -> Option<(&WorkspaceFs, RelPath)> {
        (self.roots.iter()).find_map(|fs| {
            path.starts_with(fs.join(&fs.relative(Path::new("")).ok()?))
                .then(|| Some((fs, fs.relative(path).ok()?)))?
        })
    }

    /// The text of a file, with its stamp from before it was read.
    fn text(&mut self, path: &Path) -> Option<(Arc<str>, Stamp)> {
        let was = stamp(path).filter(|_| !is_link(path))?;
        let size = std::fs::symlink_metadata(path).ok()?.len();
        if size > MAX_FILE || self.read + size > MAX_READ {
            self.skipped += 1;
            return None;
        }
        self.read += size;
        let (fs, rel) = self.place(path)?;
        let stop = || self.stop.load(Ordering::Relaxed);
        let bytes = fs.read(&rel, MAX_FILE as usize, &stop).ok()?;
        let text = String::from_utf8(bytes).ok().filter(|t| !t.contains('\0'));
        Some((text?.into(), was))
    }

    /// A value that is a file of its own.
    fn value(&mut self, path: &Path) -> (Value, Option<Stamp>) {
        let Some(was) = stamp(path).filter(|_| !is_link(path)) else {
            return (Value::None, None);
        };
        if is_picture(path) {
            return (Value::Picture(path.to_path_buf()), Some(was));
        }
        match self.text(path) {
            Some((text, was)) => (Value::Text(text), Some(was)),
            None => {
                let size = std::fs::symlink_metadata(path).map_or(0, |m| m.len());
                (Value::Bytes(size), Some(was))
            }
        }
    }

    fn read(mut self, files: &[PathBuf]) -> Option<Listing> {
        let mut wanted: BTreeSet<PathBuf> = BTreeSet::new();
        // Received files are mostly ignored by version control, and then
        // not among the files of the folder: look beside the sources.
        let mut folders: BTreeSet<PathBuf> = BTreeSet::new();
        for file in files {
            let Some(folder) = file.parent() else {
                continue;
            };
            let kind = kind_of(file);
            if kind.is_some() {
                wanted.insert(file.clone());
                folders.insert(folder.to_path_buf());
                if kind == Some(Kind::Picture) {
                    folders.insert(folder.join("__received_output__"));
                }
            }
            match language(file) {
                Some("rust") => {
                    folders.insert(folder.to_path_buf());
                    folders.insert(folder.join("snapshots"));
                }
                Some("dotnet") => {
                    folders.insert(folder.to_path_buf());
                }
                _ => {}
            }
        }
        if folders.len() > MAX_FOLDERS {
            let note = format!("Only {MAX_FOLDERS} folders were looked into for new values.");
            self.out.notes.push(note);
        }
        for folder in folders.iter().take(MAX_FOLDERS) {
            self.stopped()?;
            // A folder behind a link is none of this one's.
            let real = std::fs::symlink_metadata(folder).is_ok_and(|m| m.is_dir());
            let Ok(entries) = std::fs::read_dir(folder) else {
                continue;
            };
            for entry in entries.flatten().filter(|_| real) {
                let path = entry.path();
                if kind_of(&path).is_some() && entry.file_type().is_ok_and(|t| t.is_file()) {
                    wanted.insert(path);
                }
            }
        }
        if wanted.len() > MAX_FILES {
            self.skipped += wanted.len() - MAX_FILES;
        }
        let mut pairs: BTreeSet<(Tool, PathBuf)> = BTreeSet::new();
        for path in wanted.iter().take(MAX_FILES) {
            self.stopped()?;
            self.out.files += 1;
            match kind_of(path)? {
                Kind::Snap => self.snap(path),
                Kind::Inline => self.inline(path),
                Kind::Ambr => self.ambr(path),
                // Both files of a pair name the expected one.
                Kind::SnapNew => {
                    pairs.insert((Tool::Insta, path.with_extension("")));
                }
                Kind::Verify => {
                    let (verified, _) = names::verify_pair(&name_of(path))?;
                    pairs.insert((Tool::Verify, path.with_file_name(verified)));
                }
                Kind::Picture => {
                    pairs.insert((Tool::JestImages, path.clone()));
                }
                Kind::ReceivedPicture => {
                    let name = name_of(path);
                    let name = name.strip_suffix("-received.png")?;
                    let folder = path.parent()?.parent()?;
                    let expected = folder.join(format!("{name}-snap.png"));
                    pairs.insert((Tool::JestImages, expected));
                }
            }
        }
        for (tool, path) in pairs {
            self.stopped()?;
            if is_link(&path) {
                self.linked += 1;
                continue;
            }
            match tool {
                Tool::Insta => self.insta(&path),
                Tool::Verify => self.verify(&path),
                _ => self.jest_picture(&path),
            }
        }
        let mut out = self.out;
        if self.skipped > 0 {
            out.notes.push(format!(
                "{} files were not read: they are too large, or too many.",
                self.skipped
            ));
        }
        if self.linked > 0 {
            out.notes.push(format!(
                "{} expected values are links to other files and are not shown.",
                self.linked
            ));
        }
        if self.unread > 0 {
            out.notes.push(format!(
                "{} values could not be read: they hold more than the tools write.",
                self.unread
            ));
        }
        out.items.sort_by(|a, b| {
            let rank = |i: &Item| match i.state {
                State::Waiting(_) => 0,
                State::Inline(_) => 1,
                State::Unknown => 2,
                State::Accepted => 3,
                State::Lost(_) => 4,
                State::Quiet => 5,
            };
            (rank(a), &a.file, &a.name).cmp(&(rank(b), &b.file, &b.name))
        });
        if out.items.len() > MAX_ITEMS {
            let more = out.items.len() - MAX_ITEMS;
            out.notes
                .push(format!("{more} more values are not listed."));
            out.items.truncate(MAX_ITEMS);
        }
        // Texts of files where nothing waits are not needed any more.
        let waits: BTreeSet<&PathBuf> = (out.items.iter())
            .filter(|i| matches!(i.state, State::Waiting(_)))
            .map(|i| &i.file)
            .collect();
        out.texts.retain(|path, _| waits.contains(path));
        let mut watched = BTreeMap::new();
        for item in &out.items {
            if let Some(w) = item.waiting() {
                watched.insert(item.file.clone(), w.basis.0);
                watched.extend(w.received.iter().map(|r| (r.clone(), w.basis.1)));
            }
        }
        out.watched = watched.into_iter().take(MAX_LOOKED).collect();
        Some(out)
    }

    fn stopped(&self) -> Option<()> {
        (!self.stop.load(Ordering::Relaxed)).then_some(())
    }

    fn push(&mut self, item: Item) {
        self.out.items.push(item);
    }

    /// The test that made `name`, of those in `file`.
    fn test_in(&self, tool: Tool, name: &str, file: &Path) -> Option<&'a Known> {
        test_among(tool, name, self.by_file.get(file)?)
    }

    /// Whether the tests of `file` are known at all.
    fn knows(&self, file: &Path) -> bool {
        self.by_file.contains_key(file)
    }

    // ---- Jest, Vitest and insta ------------------------------------------

    fn snap(&mut self, path: &Path) {
        let Some((text, was)) = self.text(path) else {
            return;
        };
        if insta::read(&text).is_some() {
            return self.insta_read(path, Some((text, was)), None);
        }
        if !text.contains("exports[`") {
            return;
        }
        let tool = jest::tool(&text);
        let (entries, unread) = jest::read(&text);
        self.unread += unread;
        // `__snapshots__/cart.test.ts.snap` is of `cart.test.ts` above it.
        let source = (path.parent())
            .filter(|p| p.file_name().is_some_and(|n| n == "__snapshots__"))
            .and_then(|p| Some(p.parent()?.join(path.file_stem()?)));
        let there = source.as_ref().is_some_and(|s| stamp(s).is_some());
        let known = source.as_deref().is_some_and(|s| self.knows(s));
        let failed: Vec<&Known> = (source.iter())
            .filter_map(|s| self.by_file.get(s.as_path()))
            .flatten()
            .filter(|t| t.failed.is_some())
            .copied()
            .collect();
        for entry in entries {
            let test = (source.as_deref()).and_then(|s| self.test_in(tool, &entry.name, s));
            let said = failed.iter().find_map(|t| {
                let text = t.failed.as_deref()?;
                Some((*t, printed::new_value(text, &entry.name, &entry.value)?))
            });
            let state = match &said {
                Some((_, New::Value(new))) => State::Waiting(Box::new(Waiting {
                    same_data: ide_snapshots::same_data(&entry.value, new),
                    old: Value::Text(entry.value.trim_matches('\n').into()),
                    new: Value::Text(new.as_str().into()),
                    received: None,
                    basis: (Some(was), None),
                    at: Some(entry.at),
                })),
                Some((_, New::There)) => State::Accepted,
                Some((_, New::Unfit)) => State::Unknown,
                None if source.is_some() && !there => State::Lost(Lost::File),
                None if known && test.is_none() => State::Lost(Lost::Name),
                None => State::Quiet,
            };
            self.push(Item {
                tool,
                file: path.to_path_buf(),
                name: entry.name,
                source: source.clone().filter(|_| there).map(|s| (s, None)),
                test: said.map(|(t, _)| t).or(test).map(|t| t.of.clone()),
                state,
            });
        }
        self.out.texts.insert(path.to_path_buf(), text);
    }

    /// A pending file of insta, by the name of the expected one.
    fn insta(&mut self, path: &Path) {
        let mut pending = path.as_os_str().to_owned();
        pending.push(".new");
        let pending = PathBuf::from(pending);
        let Some(new) = self.text(&pending) else {
            return;
        };
        // It was listed as one without a new value.
        let out = &mut self.out.items;
        out.retain(|i| !(i.tool == Tool::Insta && i.file == path));
        let old = self.text(path);
        self.insta_read(path, old, Some((pending, new.0, new.1)));
    }

    fn insta_read(
        &mut self,
        path: &Path,
        old: Option<(Arc<str>, Stamp)>,
        new: Option<(PathBuf, Arc<str>, Stamp)>,
    ) {
        let name = name_of(path);
        let name = name.strip_suffix(".snap").unwrap_or(&name).to_owned();
        let held = old.as_ref().and_then(|(t, _)| insta::read(t));
        let made = new.as_ref().and_then(|(_, t, _)| insta::read(t));
        if new.is_some() && made.is_none() {
            self.unread += 1;
            return;
        }
        let Some(head) = made.as_ref().or(held.as_ref()) else {
            return;
        };
        // The source is named from the Cargo workspace's folder.
        let source = head.source.as_ref().and_then(|s| {
            let up = path.ancestors().skip(1);
            up.map(|a| a.join(s)).find(|p| {
                p.components()
                    .all(|c| !matches!(c, std::path::Component::ParentDir))
                    && self.place(p).is_some()
                    && stamp(p).is_some()
            })
        });
        let line = head.line;
        let mut test = (source.as_deref()).and_then(|s| self.test_in(Tool::Insta, &name, s));
        if test.is_none()
            && let (Some(line), Some(all)) = (
                line,
                source
                    .as_deref()
                    .and_then(|s| self.by_file.get(s))
                    .filter(|all| !all.is_empty()),
            )
        {
            // A name that the test gave: the test that starts last before
            // the assertion.
            test = (all.iter())
                .filter(|t| t.line.is_some_and(|l| l <= line))
                .max_by_key(|t| t.line)
                .copied();
        }
        let binary = held.as_ref().or(made.as_ref()).is_some_and(|s| s.binary)
            || made.as_ref().is_some_and(|s| s.binary);
        let state = match (&new, &made) {
            (Some((_, _, _)), Some(_)) if binary => State::Unknown,
            (Some((pending, _, new_was)), Some(made)) => {
                let old_body = held.as_ref().map_or("", |h| h.body);
                State::Waiting(Box::new(Waiting {
                    same_data: held.is_some() && ide_snapshots::same_data(old_body, made.body),
                    old: held
                        .as_ref()
                        .map_or(Value::None, |h| Value::Text(h.body.into())),
                    new: Value::Text(made.body.into()),
                    received: Some(pending.clone()),
                    basis: (old.as_ref().map(|o| o.1), Some(*new_was)),
                    at: None,
                }))
            }
            _ if head.source.is_some() && source.is_none() => State::Lost(Lost::File),
            _ => match source.clone().filter(|_| test.is_none()) {
                Some(source) if !self.writes(&source, &name) => State::Lost(Lost::Name),
                _ => State::Quiet,
            },
        };
        if let Some((_, text, _)) = new {
            // What is accepted is made of the pending file.
            self.out.texts.insert(path.to_path_buf(), text);
        }
        self.push(Item {
            tool: Tool::Insta,
            file: path.to_path_buf(),
            name,
            source: source.map(|s| (s, line)),
            test: test.map(|t| t.of.clone()),
            state,
        });
    }

    /// Whether the source holds the name of a snapshot. Names can be made
    /// while the tests run, so a `false` proves nothing.
    fn writes(&mut self, source: &Path, name: &str) -> bool {
        let Some(words) = names::written_as(Tool::Insta, name) else {
            return true;
        };
        if !self.sources.contains_key(source) {
            let text = self.text(source).map(|t| t.0);
            self.sources.insert(source.to_path_buf(), text);
        }
        (self.sources.get(source).cloned().flatten()).is_none_or(|text| text.contains(words))
    }

    fn inline(&mut self, path: &Path) {
        let name = name_of(path);
        let of = name
            .strip_prefix('.')
            .and_then(|n| n.strip_suffix(".pending-snap"));
        let Some(source) = of.map(|n| path.with_file_name(n)) else {
            return;
        };
        let Some((text, was)) = self.text(path) else {
            return;
        };
        for found in insta::inline(&text) {
            let name = found.name.unwrap_or_else(|| format!("line {}", found.line));
            let test = self.test_in(Tool::Insta, &name, &source);
            self.push(Item {
                tool: Tool::Insta,
                file: source.clone(),
                source: Some((source.clone(), Some(found.line))),
                test: test.map(|t| t.of.clone()),
                state: State::Inline(Box::new(Waiting {
                    same_data: ide_snapshots::same_data(&found.old, &found.new),
                    old: Value::Text(found.old.into()),
                    new: Value::Text(found.new.into()),
                    received: Some(path.to_path_buf()),
                    basis: (stamp(&source), Some(was)),
                    at: None,
                })),
                name,
            });
        }
    }

    // ---- the others -------------------------------------------------------

    fn ambr(&mut self, path: &Path) {
        let Some((text, _)) = self.text(path) else {
            return;
        };
        let source = (path.parent())
            .and_then(Path::parent)
            .and_then(|p| Some(p.join(path.file_stem()?).with_extension("py")));
        let Some(source) = source else {
            return;
        };
        let there = stamp(&source).is_some();
        let known = self.knows(&source);
        for entry in syrupy::read(&text) {
            let test = self.test_in(Tool::Syrupy, &entry.name, &source);
            // It prints a part of the difference at most.
            let differs = test
                .and_then(|t| t.failed.as_deref())
                .is_some_and(|d| d.contains("[+ received]") && d.contains("[- snapshot]"));
            let state = if differs {
                State::Unknown
            } else if !there {
                State::Lost(Lost::File)
            } else if known && test.is_none() {
                State::Lost(Lost::Name)
            } else {
                State::Quiet
            };
            self.push(Item {
                tool: Tool::Syrupy,
                file: path.to_path_buf(),
                name: entry.name,
                source: there.then(|| (source.clone(), None)),
                test: test.map(|t| t.of.clone()),
                state,
            });
        }
    }

    fn verify(&mut self, path: &Path) {
        let file = name_of(path);
        let Some((_, received)) = names::verify_pair(&file) else {
            return;
        };
        let received = path.with_file_name(received);
        let name = file.rsplit_once(".verified.").map_or(&*file, |(n, _)| n);
        // Verify puts it beside the source of the test.
        let beside: Vec<&Known> = (self.tests.iter())
            .filter(|t| t.file.as_deref().and_then(Path::parent) == path.parent())
            .filter(|t| t.file.as_deref().and_then(language) == Some("dotnet"))
            .collect();
        let test = test_among(Tool::Verify, name, &beside)
            .or_else(|| test_among(Tool::Verify, name, &self.loose));
        let class = name.split('.').next().unwrap_or(name);
        let known = (beside.iter().chain(&self.loose)).any(|t| {
            let class_of = t.tail.rsplit_once('.').map(|(c, _)| c);
            class_of.is_some_and(|c| c.rsplit(['.', '+']).next() == Some(class))
        });
        let (new, new_was) = self.value(&received);
        let (old, old_was) = self.value(path);
        let state = if new != Value::None {
            let same_data = match (&old, &new) {
                (Value::Text(a), Value::Text(b)) => ide_snapshots::same_data(a, b),
                _ => false,
            };
            State::Waiting(Box::new(Waiting {
                old,
                new,
                received: Some(received),
                same_data,
                basis: (old_was, new_was),
                at: None,
            }))
        } else if known && test.is_none() {
            State::Lost(Lost::Name)
        } else {
            State::Quiet
        };
        self.push(Item {
            tool: Tool::Verify,
            file: path.to_path_buf(),
            name: name.to_owned(),
            source: test.and_then(|t| Some((t.file.clone()?, t.line))),
            test: test.map(|t| t.of.clone()),
            state,
        });
    }

    fn jest_picture(&mut self, path: &Path) {
        let name = name_of(path);
        let name = name.strip_suffix("-snap.png").unwrap_or(&name).to_owned();
        let Some(folder) = path.parent() else {
            return;
        };
        let received = folder
            .join("__received_output__")
            .join(format!("{name}-received.png"));
        // It can be of every test file beside the folder.
        let near: Vec<&Known> = (self.tests.iter())
            .filter(|t| t.file.as_deref().and_then(Path::parent) == folder.parent())
            .filter(|t| t.file.as_deref().and_then(language) == Some("js"))
            .collect();
        let test = test_among(Tool::JestImages, &name, &near);
        let (new, new_was) = self.value(&received);
        let (old, old_was) = self.value(path);
        let state = if new == Value::None {
            State::Quiet
        } else {
            State::Waiting(Box::new(Waiting {
                old,
                new,
                received: Some(received),
                same_data: false,
                basis: (old_was, new_was),
                at: None,
            }))
        };
        self.push(Item {
            tool: Tool::JestImages,
            file: path.to_path_buf(),
            name,
            source: test.and_then(|t| Some((t.file.clone()?, t.line))),
            test: test.map(|t| t.of.clone()),
            state,
        });
    }
}

fn test_among<'a>(tool: Tool, name: &str, tests: &[&'a Known]) -> Option<&'a Known> {
    let tails: Vec<&str> = tests.iter().map(|t| t.tail.as_str()).collect();
    names::test_of(tool, name, &tails).map(|i| tests[i])
}

/// What a file name says.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Kind {
    Snap,
    SnapNew,
    Inline,
    Ambr,
    Verify,
    Picture,
    ReceivedPicture,
}

fn kind_of(path: &Path) -> Option<Kind> {
    let name = path.file_name()?.to_str()?;
    let below = |folder: &str| {
        path.parent()
            .is_some_and(|p| p.file_name().is_some_and(|n| n == folder))
    };
    if name.ends_with(".snap") {
        Some(Kind::Snap)
    } else if name.ends_with(".snap.new") {
        Some(Kind::SnapNew)
    } else if name.starts_with('.') && name.ends_with(".pending-snap") {
        Some(Kind::Inline)
    } else if name.ends_with(".ambr") && below("__snapshots__") {
        Some(Kind::Ambr)
    } else if name.ends_with("-snap.png") && below("__image_snapshots__") {
        Some(Kind::Picture)
    } else if name.ends_with("-received.png") && below("__received_output__") {
        Some(Kind::ReceivedPicture)
    } else {
        names::verify_pair(name).map(|_| Kind::Verify)
    }
}

// ---- the session's side --------------------------------------------------------

/// Empty while the extension is off.
#[derive(Debug, Default)]
pub(crate) struct Snapshots {
    on: bool,
    listing: Option<Arc<Listing>>,
    /// Counts the listings.
    turn: u64,
    /// What a listing rests on, besides the files themselves.
    seen: Option<Seen>,
    running: Option<(JobId, Arc<AtomicBool>)>,
    looked: Option<Instant>,
    pictures: Option<Shown>,
    accepted: Option<TransactionId>,
}

/// What changes when a listing may be out of date.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Seen {
    runs: usize,
    tests: usize,
    resources: u64,
    files: usize,
}

/// The pictures that were asked for.
#[derive(Debug)]
struct Shown {
    of: (Option<PathBuf>, PathBuf),
    leeway: Leeway,
    turn: u64,
    running: Option<(JobId, Arc<AtomicBool>)>,
    answer: Option<Result<Pictures, String>>,
}

fn view() -> Presentation {
    Presentation::View(ViewDescriptor {
        id: VIEW.into(),
        title: "Snapshots".into(),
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
    pub fn snapshots_on(&self) -> bool {
        self.snapshots.on
    }

    /// Register the window and the commands while the extension is on, and
    /// forget what was read when it goes.
    pub(crate) fn snapshots_sync(&mut self) {
        let want = (self.extensions.records().iter()).any(|r| r.id == EXTENSION && r.is_enabled());
        if want == self.snapshots.on {
            return;
        }
        self.close_snapshots();
        self.snapshots.accepted = None;
        self.snapshots.on = want;
        if want {
            let all = COMMANDS.map(|(id, title)| {
                CommandDescriptor::frontend(COMMAND_OWNER, id, title, "Test", &[])
            });
            for err in self.register_commands(all) {
                debug_assert!(false, "Snapshot Testing command: {err}");
            }
            if let Err(err) = self.register_presentation(view()) {
                debug_assert!(false, "Snapshot Testing view: {err}");
            }
        } else {
            self.unregister_first_party_presentation(VIEW);
            for (id, _) in COMMANDS {
                self.unregister_command(id, &CommandSource::Frontend(COMMAND_OWNER.into()));
            }
        }
    }

    /// Keep the listing up to date. The window calls it while it is drawn;
    /// nothing is read otherwise.
    pub fn look_at_snapshots(&mut self, now: Instant) {
        if !self.snapshots.on || self.roots.is_empty() || self.snapshots.running.is_some() {
            return;
        }
        // The files of the folders, listed again when some came or went.
        if self.request_file_list().is_err() || !self.file_list_ready() || self.file_list_stale() {
            return;
        }
        let seen = self.snapshots_rest_on();
        let due =
            (self.snapshots.looked).is_none_or(|at| now.saturating_duration_since(at) >= LOOK);
        let changed = self.snapshots.seen.as_ref() != Some(&seen)
            || (due && {
                self.snapshots.looked = Some(now);
                let listing = self.snapshots.listing.as_deref();
                listing.is_none_or(|l| l.watched.iter().any(|(path, was)| stamp(path) != *was))
            });
        if changed {
            self.read_snapshots();
        }
    }

    fn snapshots_rest_on(&self) -> Seen {
        let over = |s: &TestRunState| !matches!(s, TestRunState::Running);
        Seen {
            runs: (self.test_runs().iter())
                .filter(|r| over(&r.state))
                .map(|r| r.id.0 as usize)
                .max()
                .unwrap_or(0),
            tests: self.test_explorer.all_nodes().count(),
            resources: self.resources_version(),
            files: self.listed_files().len(),
        }
    }

    /// Read the snapshot files of the open folders.
    pub fn read_snapshots(&mut self) {
        if !self.snapshots.on {
            return;
        }
        self.stop_snapshots();
        let seen = self.snapshots_rest_on();
        let what = What::List {
            roots: (self.roots.iter().map(|r| r.root().to_path_buf())).collect(),
            files: self.listed_files_shared(),
            tests: self.known_tests(),
        };
        if let Some(job) = self.submit_snapshots(what) {
            self.snapshots.running = Some(job);
            self.snapshots.seen = Some(seen);
        }
    }

    fn submit_snapshots(&mut self, what: What) -> Option<(JobId, Arc<AtomicBool>)> {
        let stop = Arc::new(AtomicBool::new(false));
        let work = Work {
            what,
            stop: Arc::clone(&stop),
        };
        // When Sorite is busy, the next look asks again.
        let job = (self.background.submit(Job::Snapshots(Box::new(work)))).ok()?;
        self.jobs.insert(job, PendingJob::Snapshots);
        Some((job, stop))
    }

    fn known_tests(&self) -> Vec<Known> {
        let all = self.test_explorer.all_nodes();
        all.filter(|(_, n)| n.item.kind == TestKind::Test)
            .filter_map(|(project, node)| {
                let file = node.location.as_ref().map(|(file, _)| file.clone());
                let (of, tail) = node.item.id.split_once("::")?;
                // .NET finds tests by asking the built program, which does
                // not say where they are.
                if file.is_none() && !of.ends_with("proj") {
                    return None;
                }
                let failed = matches!(node.status, TestStatus::Failed | TestStatus::Errored);
                let last = node.records.last();
                Some(Known {
                    file,
                    tail: tail.to_owned(),
                    failed: failed.then(|| node.details.clone()).flatten(),
                    line: node.location.as_ref().map(|(_, line)| *line),
                    of: Of {
                        project: project.to_owned(),
                        id: node.item.id.clone(),
                        status: node.status,
                        at: last.map(|r| r.at),
                        revision: last.and_then(|r| r.revision.clone()),
                        stale: node.stale,
                    },
                })
            })
            .collect()
    }

    pub fn snapshots(&self) -> Option<&Arc<Listing>> {
        self.snapshots.listing.as_ref()
    }

    /// Changes with every listing.
    pub fn snapshots_turn(&self) -> u64 {
        self.snapshots.turn
    }

    pub fn reading_snapshots(&self) -> bool {
        self.snapshots.running.is_some()
    }

    fn stop_snapshots(&mut self) {
        if let Some((job, stop)) = self.snapshots.running.take() {
            stop.store(true, Ordering::Relaxed);
            self.background.cancel(job);
        }
    }

    /// The window closed: forget what was read.
    pub fn close_snapshots(&mut self) {
        self.stop_snapshots();
        self.forget_snapshot_pictures();
        self.snapshots = Snapshots {
            on: self.snapshots.on,
            turn: self.snapshots.turn,
            accepted: self.snapshots.accepted,
            ..Snapshots::default()
        };
    }

    pub(super) fn finish_snapshots(&mut self, outcome: Outcome) {
        let Outcome::Snapshots(done) = outcome else {
            return;
        };
        let state = &mut self.snapshots;
        let is = |running: &Option<(JobId, Arc<AtomicBool>)>| {
            (running.as_ref()).is_some_and(|(_, stop)| Arc::ptr_eq(stop, &done.stop))
        };
        match done.found {
            Found::List(listing) if is(&state.running) => {
                state.running = None;
                if let Some(listing) = listing {
                    state.listing = Some(Arc::new(listing));
                    state.turn += 1;
                }
            }
            Found::Pictures(found) => {
                if let Some(shown) = state.pictures.as_mut().filter(|s| is(&s.running)) {
                    shown.running = None;
                    shown.answer = Some(found);
                }
            }
            Found::List(_) => {}
        }
    }

    // ---- pictures ---------------------------------------------------------

    /// The two pictures of a snapshot that waits, drawn and compared.
    /// `None` while that is worked out.
    pub fn snapshot_pictures(
        &mut self,
        item: &Item,
        leeway: &Leeway,
    ) -> Option<&Result<Pictures, String>> {
        let waiting = item.waiting()?;
        let Value::Picture(new) = &waiting.new else {
            return None;
        };
        let old = match &waiting.old {
            Value::Picture(old) => Some(old.clone()),
            _ => None,
        };
        let of = (old, new.clone());
        let turn = self.snapshots.turn;
        let same = (self.snapshots.pictures.as_ref())
            .is_some_and(|s| s.of == of && s.leeway == *leeway && s.turn == turn);
        if !same {
            self.forget_snapshot_pictures();
            let root = self.owner_root(new)?.root().to_path_buf();
            let what = What::Pictures {
                root,
                old: of.0.clone(),
                new: of.1.clone(),
                leeway: leeway.clone(),
            };
            let running = self.submit_snapshots(what)?;
            self.snapshots.pictures = Some(Shown {
                of,
                leeway: leeway.clone(),
                turn,
                running: Some(running),
                answer: None,
            });
        }
        self.snapshots.pictures.as_ref()?.answer.as_ref()
    }

    pub fn forget_snapshot_pictures(&mut self) {
        if let Some((job, stop)) = self.snapshots.pictures.take().and_then(|s| s.running) {
            stop.store(true, Ordering::Relaxed);
            self.background.cancel(job);
        }
    }

    // ---- changing files ---------------------------------------------------

    /// The files that change when the new values of `chosen` (indices of
    /// the listing) are accepted. Nothing is changed.
    ///
    /// # Errors
    ///
    /// Why they cannot be: a file changed since it was read, is open with
    /// unsaved changes, or a value is not one that can be accepted here.
    pub fn accept_snapshots(&self, chosen: &[usize]) -> Result<Change, String> {
        let listing = self.snapshots.listing.clone();
        let listing = listing.ok_or("No snapshots were read yet.")?;
        let mut ops = Vec::new();
        let mut basis: Vec<(PathBuf, Option<Stamp>)> = Vec::new();
        // Values of one file are written together.
        let mut shared: BTreeMap<&Path, Vec<(Range<usize>, &str)>> = BTreeMap::new();
        let mut count = 0;
        for &i in chosen {
            let item = listing.items.get(i).ok_or("The list changed.")?;
            let State::Waiting(w) = &item.state else {
                return Err(format!("{} cannot be accepted here.", item.name));
            };
            count += 1;
            basis.push((item.file.clone(), w.basis.0));
            let Some(received) = &w.received else {
                if let (Some(at), Value::Text(new)) = (&w.at, &w.new) {
                    let all = shared.entry(&item.file).or_default();
                    all.push((at.clone(), new));
                }
                continue;
            };
            basis.push((received.clone(), w.basis.1));
            let whole = match (item.tool, &w.new) {
                (Tool::Insta, _) => {
                    let text = listing.texts.get(&item.file);
                    let made = text.and_then(|t| insta::accepted(t));
                    Some(made.ok_or("The pending file cannot be read.")?)
                }
                (_, Value::Text(text)) => Some(text.as_ref().to_owned()),
                _ => None,
            };
            let gone = |path: &Path| ResourceOp::Delete {
                path: path.to_path_buf(),
                discard_unsaved: false,
            };
            if let Some(text) = whole {
                ops.push(ResourceOp::Write {
                    path: item.file.clone(),
                    text,
                });
                ops.push(gone(received));
            } else {
                if w.old != Value::None {
                    ops.push(gone(&item.file));
                }
                ops.push(ResourceOp::Move {
                    from: received.clone(),
                    to: item.file.clone(),
                });
            }
        }
        for (path, new) in shared {
            let text = listing.texts.get(path).ok_or("The list changed.")?;
            ops.push(ResourceOp::Write {
                path: path.to_path_buf(),
                text: jest::with_values(text, new),
            });
        }
        let title = match count {
            1 => "Accept 1 snapshot".to_owned(),
            n => format!("Accept {n} snapshots"),
        };
        self.snapshot_change(title, ops, &basis, count)
    }

    /// The received files that are deleted when the new values of `chosen`
    /// are turned down. The expected ones stay as they are.
    ///
    /// # Errors
    ///
    /// As [`Ide::accept_snapshots`].
    pub fn reject_snapshots(&self, chosen: &[usize]) -> Result<Change, String> {
        let listing = self.snapshots.listing.clone();
        let listing = listing.ok_or("No snapshots were read yet.")?;
        let (mut ops, mut basis) = (Vec::new(), Vec::new());
        for &i in chosen {
            let item = listing.items.get(i).ok_or("The list changed.")?;
            if let State::Waiting(w) = &item.state
                && let Some(received) = &w.received
            {
                basis.push((received.clone(), w.basis.1));
                ops.push(ResourceOp::Delete {
                    path: received.clone(),
                    discard_unsaved: false,
                });
            }
        }
        if ops.is_empty() {
            return Err(
                "There is no file to delete: these new values are only in what the run printed."
                    .into(),
            );
        }
        let count = ops.len();
        let title = match count {
            1 => "Delete 1 received value".to_owned(),
            n => format!("Delete {n} received values"),
        };
        self.snapshot_change(title, ops, &basis, count)
    }

    fn snapshot_change(
        &self,
        title: String,
        resources: Vec<ResourceOp>,
        basis: &[(PathBuf, Option<Stamp>)],
        snapshots: usize,
    ) -> Result<Change, String> {
        for (path, was) in basis {
            if stamp(path) != *was {
                return Err(format!(
                    "{} changed since it was read. Look at it again first.",
                    name_of(path)
                ));
            }
        }
        let proposal = EditProposal {
            title,
            source: ProposalSource::User,
            explanation: String::new(),
            evidence: Vec::new(),
            changes: Vec::new(),
            resources,
            kind: Default::default(),
        };
        let steps = (self.preview_proposal_resources(&proposal)).map_err(|c| reasons(&c))?;
        Ok(Change {
            proposal,
            steps,
            snapshots,
        })
    }

    /// Change the files as a person saw them. Each must still be what it
    /// was then.
    ///
    /// # Errors
    ///
    /// Why nothing was changed.
    pub fn apply_snapshot_change(&mut self, change: &Change) -> Result<(), String> {
        let made = self
            .apply_reviewed_with_resources(&change.proposal, &|_, _| true, &[], &change.steps)
            .map_err(|c| reasons(&c))?;
        self.snapshots.accepted = Some(made.0);
        Ok(())
    }

    /// The last change that can still be taken back: its title.
    pub fn undoable_snapshot_change(&self) -> Option<&str> {
        let id = self.snapshots.accepted?;
        (self.resource_transactions().iter())
            .find(|r| r.undoable() && r.of_text() == Some(id))
            .map(|r| r.title.as_str())
    }

    /// Put the files back as they were before the last change.
    ///
    /// # Errors
    ///
    /// Why nothing was: a file changed since.
    pub fn undo_snapshot_change(&mut self) -> Result<(), String> {
        let id = (self.snapshots.accepted).ok_or("There is nothing to undo.")?;
        self.undo_change(id).map_err(|c| reasons(&c))
    }

    /// The test at or above the caret: its project and id.
    ///
    /// # Errors
    ///
    /// Why there is none.
    pub fn snapshot_test_at(&self, doc: DocumentId) -> Result<(String, String), String> {
        let (project, item) = crate::command_handlers::test_at_cursor(self, doc)?;
        match item.kind {
            TestKind::Test => Ok((project, item.id)),
            TestKind::Suite => Err("Put the caret in a test, not in front of the first one".into()),
        }
    }
}

fn reasons(conflicts: &[crate::transaction::Conflict]) -> String {
    let all: Vec<String> = conflicts.iter().take(3).map(ToString::to_string).collect();
    all.join("; ")
}
