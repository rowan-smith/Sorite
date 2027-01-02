//! Generated Code Explorer (`sorite.generated-code`, P4E-057): the host's
//! side. `ide_generated_code` reads what a generated file says about itself.
//! Here is where such files are looked for, whether what they were made from
//! has changed since, and how a macro's expansion opens in its own tab.
//!
//! Nothing is looked for until a person asks. Files are found in the build
//! folders that the project model and Cargo name; they are never written,
//! and while they are listed they are not edited either. What the language
//! server and the compiler say is shown as they said it.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::{Component, Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::SystemTime;

use ide_artifacts::{DocumentEntry, Inspection, LISTING_KEY, Provenance, VirtualDocument};
use ide_contracts::Origin;
use ide_generated_code::{Lines, Place, build_script_inputs, facts, place};
use ide_languages::lsp::lsp_types;
use ide_languages::lsp::semantic::SemanticRequest;
use ide_languages::project_model::SourceSetKind;
use ide_languages::provider::TaskAction;

use super::Ide;
use crate::artifacts::{ArtifactId, BuildProfile, ListingRequest};
use crate::background::{Job, JobId, Outcome};
use crate::commands::{CommandDescriptor, CommandSource};
use crate::documents::DocumentId;
use crate::presentation::{Dock, Presentation, ViewContent, ViewDescriptor};
use crate::semantics::Purpose;
use crate::tasks::{RunId, TaskCommand, TaskId};
use crate::workspace_fs::{EntryKind, Visit, WalkBudget, WorkspaceFs};

pub const EXTENSION: &str = "sorite.generated-code";
const COMMAND_OWNER: &str = EXTENSION;
/// The tool window.
pub const VIEW: &str = "sorite.generated-code.files";
/// Looks for generated files and shows them.
pub const SHOW: &str = "sorite.generated-code.show";
/// The macro at the caret, expanded, in a tab.
pub const EXPAND: &str = "sorite.generated-code.expand";
/// The C or C++ file after the preprocessor, in a tab.
pub const PREPROCESS: &str = "sorite.generated-code.preprocess";
/// From a generated line to the line that it came from.
pub const ORIGIN: &str = "sorite.generated-code.origin";
/// From a line to the generated ones that came from it.
pub const MADE: &str = "sorite.generated-code.made";
const COMMANDS: [(&str, &str, &str); 5] = [
    (SHOW, "Show Generated Code", "View"),
    (EXPAND, "Show Macro Expansion", "Go"),
    (PREPROCESS, "Show Preprocessed Source", "Go"),
    (ORIGIN, "Go to Origin of Generated Line", "Go"),
    (MADE, "Go to Code Generated from Line", "Go"),
];

/// The most files that are listed.
pub const MAX_FILES: usize = 5_000;
/// How much of a file is read for the lines that came from elsewhere, and
/// of a source whose checksum is recorded.
const MAX_TEXT: usize = 4 << 20;
/// All spans that are kept together.
const MAX_SPANS: usize = 200_000;
const BUDGET: WalkBudget = WalkBudget {
    max_entries: 200_000,
    max_depth: 24,
    max_dir_entries: 20_000,
};
/// The kind of an expansion among the listings.
pub const EXPANSION: &str = "expansion";

/// Whether a generated file is what its sources make now.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum State {
    /// The sources that it names have not changed since.
    Current,
    /// This source changed after the file was written.
    OutOfDate(PathBuf),
    /// It cannot be known, and why.
    Unknown(&'static str),
}

/// A generated file that was found.
#[derive(Debug, Clone)]
pub struct File {
    pub path: PathBuf,
    /// The open folder that holds it.
    pub root: PathBuf,
    /// Who wrote it, in a few words.
    pub generator: String,
    /// The generator's full name, when `generator` is a shorter one.
    pub full_name: Option<String>,
    pub version: Option<String>,
    /// What it was made from, as it is recorded, and the file that this is
    /// when it is in the same open folder.
    pub inputs: Vec<(String, Option<PathBuf>)>,
    pub state: State,
    pub written: Option<SystemTime>,
    /// The lines that came from elsewhere.
    lines: Arc<Lines>,
}

impl File {
    /// `path` from the open folder of this file on, with `/`.
    pub fn short(&self, path: &Path) -> String {
        let path = path.strip_prefix(&self.root).unwrap_or(path);
        path.to_string_lossy().replace('\\', "/")
    }
}

/// What was found.
#[derive(Debug, Clone, Default)]
pub struct Found {
    pub files: Vec<File>,
    /// Files of earlier runs of the same build script.
    pub older: usize,
    /// Something was left out, because there is so much.
    pub cut: bool,
}

/// What is done on the background lane.
pub(crate) struct Work {
    places: Vec<(PathBuf, Vec<PathBuf>)>,
    /// The folders of the Rust packages of the open folders.
    packages: Vec<PathBuf>,
    stop: Arc<AtomicBool>,
}

impl std::fmt::Debug for Work {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Work(generated code)")
    }
}

pub(crate) struct Done {
    stop: Arc<AtomicBool>,
    found: Found,
}

/// Folders of a Cargo target folder that hold no generated source.
const NOT_IN_TARGET: [&str; 8] = [
    "deps",
    "incremental",
    "examples",
    ".fingerprint",
    "doc",
    "package",
    "tmp",
    "node_modules",
];
const SOURCES: [&str; 20] = [
    "rs", "cs", "vb", "fs", "java", "kt", "c", "h", "cc", "cpp", "cxx", "hh", "hpp", "hxx", "inc",
    "js", "ts", "py", "go", "proto",
];
/// Languages that say with `#line` where a line came from.
const WITH_LINES: [&str; 11] = [
    "cs", "vb", "c", "h", "cc", "cpp", "cxx", "hh", "hpp", "hxx", "inc",
];

fn extension(path: &Path) -> String {
    let e = path.extension().unwrap_or_default();
    e.to_string_lossy().to_ascii_lowercase()
}

fn modified(path: &Path) -> Option<SystemTime> {
    let meta = std::fs::symlink_metadata(path).ok()?;
    meta.is_file().then(|| meta.modified().ok()).flatten()
}

impl Work {
    pub(crate) fn run(self) -> Done {
        let mut found = Found::default();
        let mut spans = 0;
        let packages = self.packages.iter();
        let packages: BTreeMap<String, PathBuf> = packages
            .filter_map(|folder| Some((package_name(folder)?, folder.clone())))
            .collect();
        for (root, starts) in &self.places {
            let Ok(files) = WorkspaceFs::open(root) else {
                continue;
            };
            for start in starts {
                self.look(&files, root, start, &packages, &mut found, &mut spans);
            }
        }
        newest_of_each_script(&mut found);
        found
            .files
            .sort_by(|a, b| (&a.generator, &a.path).cmp(&(&b.generator, &b.path)));
        Done {
            stop: self.stop,
            found,
        }
    }

    fn stopped(&self) -> bool {
        self.stop.load(Ordering::Relaxed)
    }

    #[allow(clippy::too_many_arguments)]
    fn look(
        &self,
        files: &WorkspaceFs,
        root: &Path,
        start: &Path,
        packages: &BTreeMap<String, PathBuf>,
        found: &mut Found,
        spans: &mut usize,
    ) {
        let Ok(start) = files.relative(start) else {
            return;
        };
        let mut seen = Vec::new();
        let mut cut = false;
        let walk = files.walk(&start, &BUDGET, &|| self.stopped(), &mut |rel, kind| {
            let name = rel.file_name().unwrap_or_default().to_string_lossy();
            match kind {
                EntryKind::Dir if NOT_IN_TARGET.contains(&&*name) => Visit::Skip,
                EntryKind::Dir => Visit::Continue,
                EntryKind::File => {
                    let path = files.join(rel);
                    if SOURCES.contains(&extension(&path).as_str()) {
                        if found.files.len() + seen.len() >= MAX_FILES {
                            cut = true;
                            return Visit::Stop;
                        }
                        seen.push(rel.clone());
                    }
                    Visit::Continue
                }
            }
        });
        found.cut |= cut || !matches!(walk, Ok(None) | Err(_));
        for rel in seen {
            if self.stopped() {
                return;
            }
            let path = files.join(&rel);
            if found.files.iter().any(|f| f.path == path) {
                continue;
            }
            let wants = WITH_LINES.contains(&extension(&path).as_str());
            let most = if wants {
                MAX_TEXT
            } else {
                ide_generated_code::HEAD_BYTES
            };
            let Ok((bytes, _)) = files.read_head(&rel, most, &|| self.stopped()) else {
                continue;
            };
            let text = String::from_utf8_lossy(&bytes);
            let shown = rel.display().replace('\\', "/");
            let about = (shown.as_str(), &*text, wants);
            if let Some(file) = file_of(files, root, path, about, packages, spans) {
                found.files.push(file);
            }
        }
    }
}

/// What is known of one file, from its path in the folder, its text and
/// whether its language records lines. `None` for one that does not look
/// generated, such as a source in a folder that Cargo did not make.
fn file_of(
    files: &WorkspaceFs,
    root: &Path,
    path: PathBuf,
    (shown, text, wants): (&str, &str, bool),
    packages: &BTreeMap<String, PathBuf>,
    spans: &mut usize,
) -> Option<File> {
    let head = &text[..text.floor_char_boundary(ide_generated_code::HEAD_BYTES.min(text.len()))];
    let said = facts(head);
    let place = place(shown);
    if place.is_none() && !said.says_so {
        return None;
    }
    let name = path.file_name().unwrap_or_default().to_string_lossy();
    let mut lines = Lines::default();
    if wants && *spans < MAX_SPANS {
        lines = Lines::read(text, &name);
        *spans += lines.spans.len();
    }
    let written = modified(&path);
    let mut file = File {
        root: root.to_path_buf(),
        generator: said.generator.clone().unwrap_or_else(|| "Not named".into()),
        full_name: None,
        version: said.version.clone(),
        inputs: Vec::new(),
        state: State::Unknown("It does not say what it was made from."),
        written,
        lines: Arc::new(lines),
        path,
    };
    let near: Vec<&Path> = (file.path.ancestors().skip(1))
        .take_while(|p| p.starts_with(root))
        .collect();
    let inside = |base: &Path, name: &str| -> Option<PathBuf> {
        let joined = base.join(name);
        let plain = !joined.components().any(|c| c == Component::ParentDir);
        let rel = files.relative(&joined).ok().filter(|_| plain)?;
        matches!(files.check_file(&rel), Ok(true)).then(|| files.join(&rel))
    };
    let resolve = |name: &str| near.iter().find_map(|base| inside(base, name));
    let mut since = written;
    match &place {
        Some(Place::Roslyn { generator, .. }) => {
            let short = generator.rsplit('.').next().unwrap_or(generator);
            file.generator = short.to_owned();
            file.full_name = Some(generator.clone());
        }
        Some(Place::BuildScript { package, folder }) => {
            file.generator = format!("Build script of {package}");
            file.full_name = said.generator;
            let output = root.join(folder).join("output");
            let Some(base) = packages.get(package) else {
                file.state = State::Unknown("It belongs to a package outside this folder.");
                return Some(file);
            };
            let recorded = (files.relative(&output).ok())
                .and_then(|rel| files.read_head(&rel, MAX_TEXT, &|| false).ok());
            let recorded = recorded.map_or_else(Vec::new, |(bytes, _)| bytes);
            // The script may leave a file alone that would be the same.
            since = modified(&output);
            let names = build_script_inputs(&String::from_utf8_lossy(&recorded));
            file.inputs = (names.into_iter())
                .map(|name| {
                    let path = inside(base, &name);
                    (name, path)
                })
                .collect();
        }
        Some(Place::Annotations) if file.generator == "Not named" => {
            file.generator = "Annotation processor".into();
        }
        Some(Place::Annotations) => {
            let full = std::mem::take(&mut file.generator);
            file.generator = full.rsplit('.').next().unwrap_or(&full).to_owned();
            file.full_name = Some(full);
        }
        Some(Place::MsBuild) if file.generator == "Not named" => {
            file.generator = "MSBuild".into();
        }
        _ => {}
    }
    // A checksum says more than a time.
    for input in &said.inputs {
        let path = resolve(&input.path);
        if let (Some(path), Some(sum)) = (&path, &input.sha256) {
            file.state = compare(path, sum);
        }
        file.inputs.push((input.path.clone(), path));
    }
    let summed = said.inputs.iter().any(|i| i.sha256.is_some());
    for name in &file.lines.files {
        if !file.inputs.iter().any(|(n, _)| n == name) {
            file.inputs.push((name.clone(), resolve(name)));
        }
    }
    if !summed && !file.inputs.is_empty() {
        file.state = by_time(&file.inputs, since);
    }
    Some(file)
}

/// The name of the package whose manifest is in `folder`.
fn package_name(folder: &Path) -> Option<String> {
    let files = WorkspaceFs::open(folder).ok()?;
    let rel = files.relative(&folder.join("Cargo.toml")).ok()?;
    let (bytes, _) = files.read_head(&rel, 256 * 1024, &|| false).ok()?;
    let manifest: toml::Table = String::from_utf8_lossy(&bytes).parse().ok()?;
    let name = manifest.get("package")?.get("name")?.as_str()?;
    Some(name.to_owned())
}

fn compare(path: &Path, sum: &str) -> State {
    let small = std::fs::metadata(path).is_ok_and(|m| m.len() <= MAX_TEXT as u64);
    let Some(bytes) = small.then(|| std::fs::read(path).ok()).flatten() else {
        return State::Unknown("Its source cannot be read.");
    };
    let now = crate::icon_packs::sha256(&bytes);
    let now: String = now.iter().map(|b| format!("{b:02x}")).collect();
    if now == sum {
        State::Current
    } else {
        State::OutOfDate(path.to_path_buf())
    }
}

fn by_time(inputs: &[(String, Option<PathBuf>)], since: Option<SystemTime>) -> State {
    let Some(since) = since else {
        return State::Unknown("It is not known when it was written.");
    };
    let mut all = true;
    for (_, path) in inputs {
        let at = path.as_deref().and_then(modified);
        match (path, at) {
            (Some(path), Some(at)) if at > since => return State::OutOfDate(path.clone()),
            (_, Some(_)) => {}
            _ => all = false,
        }
    }
    if all {
        State::Current
    } else {
        State::Unknown("Not all files that it was made from are in this folder.")
    }
}

/// Cargo keeps the output of earlier runs of a build script, each in a
/// folder with another hash. What the last build used is the newest one.
fn newest_of_each_script(found: &mut Found) {
    let script = |f: &File| {
        let shown = f.path.to_string_lossy().replace('\\', "/");
        match place(&shown) {
            Some(Place::BuildScript { package, folder }) => {
                let above = folder.rsplit_once('/').map_or("", |(a, _)| a).to_owned();
                Some((above, package, folder))
            }
            _ => None,
        }
    };
    let mut newest: HashMap<(String, String), (Option<SystemTime>, String)> = HashMap::new();
    for file in &found.files {
        if let Some((above, package, folder)) = script(file) {
            let at = (file.written, folder);
            let best = newest.entry((above, package)).or_insert_with(|| at.clone());
            if at.0 > best.0 {
                *best = at;
            }
        }
    }
    let before = found.files.len();
    found.files.retain(|f| match script(f) {
        Some((above, package, folder)) => newest[&(above, package)].1 == folder,
        None => true,
    });
    found.older = before - found.files.len();
}

struct Looking {
    job: JobId,
    stop: Arc<AtomicBool>,
}

/// Empty while the extension is off.
#[derive(Default)]
pub(crate) struct Generated {
    on: bool,
    found: Option<Arc<Found>>,
    /// The paths of `found`: asked for in every frame.
    listed: HashSet<PathBuf>,
    /// Counts what was found, for what is made of it.
    times: u64,
    looking: Option<Looking>,
    building: Option<RunId>,
    /// The tab of the last expansion, until somebody opens it.
    opened: Option<ArtifactId>,
}

impl Generated {
    fn show(&mut self, found: Found) {
        self.listed = found.files.iter().map(|f| f.path.clone()).collect();
        self.found = Some(Arc::new(found));
        self.times += 1;
    }
}

fn view() -> Presentation {
    Presentation::View(ViewDescriptor {
        id: VIEW.into(),
        title: "Generated Code".into(),
        icon: None,
        default_dock: Dock::Right,
        when: Vec::new(),
        content: ViewContent::BuiltIn,
        refresh_on: Vec::new(),
        badge: None,
        origin: Origin::BuiltIn,
    })
}

const OFF: &str = "Generated Code Explorer is off.";

impl Ide {
    pub fn generated_code_on(&self) -> bool {
        self.generated_code.on
    }

    /// Register the window and the commands while the extension is on, and
    /// forget what was found when it goes.
    pub(crate) fn generated_code_sync(&mut self) {
        let want = (self.extensions.records().iter()).any(|r| r.id == EXTENSION && r.is_enabled());
        if want == self.generated_code.on {
            return;
        }
        self.stop_looking_for_generated();
        self.generated_code = Generated {
            on: want,
            ..Generated::default()
        };
        if want {
            let all = COMMANDS.map(|(id, title, group)| {
                CommandDescriptor::frontend(COMMAND_OWNER, id, title, group, &[])
            });
            for err in self.register_commands(all) {
                debug_assert!(false, "Generated Code command: {err}");
            }
            if let Err(err) = self.register_presentation(view()) {
                debug_assert!(false, "Generated Code view: {err}");
            }
        } else {
            self.unregister_first_party_presentation(VIEW);
            for (id, ..) in COMMANDS {
                self.unregister_command(id, &CommandSource::Frontend(COMMAND_OWNER.into()));
            }
        }
    }

    /// Look for generated files in the build folders. Nothing is run.
    ///
    /// # Errors
    ///
    /// Why it is not done.
    pub fn look_for_generated(&mut self) -> Result<(), String> {
        if !self.generated_code.on {
            return Err(OFF.into());
        }
        self.stop_looking_for_generated();
        let model = self.project_model();
        let mut places: BTreeMap<PathBuf, Vec<PathBuf>> = BTreeMap::new();
        let mut packages = Vec::new();
        for root in self.roots() {
            places.insert(root.root().to_path_buf(), Vec::new());
        }
        let mut add = |path: PathBuf| {
            let root = places.iter_mut().filter(|(r, _)| path.starts_with(r));
            if let Some((_, all)) = root.max_by_key(|(r, _)| r.as_os_str().len())
                && !all.contains(&path)
            {
                all.push(path);
            }
        };
        for project in &model.projects {
            for set in &project.source_sets {
                if set.kind == SourceSetKind::Generated {
                    add(set.path.clone());
                }
            }
            let root = project.root();
            match project.language().as_str() {
                "rust" => {
                    packages.push(root.to_path_buf());
                    // The target folder is beside the workspace's manifest.
                    let above = root
                        .ancestors()
                        .take_while(|a| (self.roots().iter()).any(|r| a.starts_with(r.root())));
                    for folder in above {
                        add(folder.join("target"));
                    }
                }
                "java" | "kotlin" => {
                    add(root.join("target/generated-sources"));
                    add(root.join("build/generated"));
                }
                _ => {}
            }
        }
        let stop = Arc::new(AtomicBool::new(false));
        let work = Work {
            places: places.into_iter().collect(),
            packages,
            stop: Arc::clone(&stop),
        };
        let job = (self.background.submit(Job::GeneratedCode(Box::new(work))))
            .map_err(|_| "Sorite is busy. Try again in a moment.")?;
        self.jobs.insert(job, super::PendingJob::GeneratedCode);
        self.generated_code.looking = Some(Looking { job, stop });
        Ok(())
    }

    fn stop_looking_for_generated(&mut self) {
        if let Some(looking) = self.generated_code.looking.take() {
            looking.stop.store(true, Ordering::Relaxed);
            self.background.cancel(looking.job);
        }
    }

    pub(super) fn finish_generated_code(&mut self, outcome: Outcome) {
        let Outcome::GeneratedCode(done) = outcome else {
            return;
        };
        let state = &mut self.generated_code;
        let ours = |l: &mut Looking| Arc::ptr_eq(&l.stop, &done.stop);
        if state.looking.take_if(ours).is_some() {
            state.show(done.found);
        }
    }

    /// What was found, with a number that changes with it.
    pub fn generated_files(&self) -> Option<(&Arc<Found>, u64)> {
        let state = &self.generated_code;
        state.found.as_ref().map(|f| (f, state.times))
    }

    /// Folders were closed: forget what was found in them.
    pub(crate) fn recheck_generated_code(&mut self) {
        let Some(found) = &self.generated_code.found else {
            return;
        };
        let open = |f: &File| self.roots().iter().any(|r| r.root() == f.root);
        if found.files.iter().all(open) {
            return;
        }
        let mut left = (**found).clone();
        left.files.retain(open);
        self.generated_code.show(left);
    }

    pub fn looking_for_generated(&self) -> bool {
        self.generated_code.looking.is_some()
    }

    /// Whether `path` is listed as generated: it is then not edited here,
    /// because the next build would undo that.
    pub(crate) fn is_listed_generated(&self, path: &Path) -> bool {
        self.generated_code.listed.contains(path)
    }

    /// The .NET build tasks, which can be asked to write down what their
    /// source generators make.
    pub fn builds_with_generated(&self) -> Vec<(TaskId, String)> {
        let dotnet = |command: &TaskCommand| match command {
            TaskCommand::Provider { project, .. } => {
                (self.project(project)).is_some_and(|p| p.language.as_str() == "csharp")
            }
            _ => false,
        };
        (self.task_configs().iter())
            .filter(|t| t.action == TaskAction::Build && !t.terminal && dotnet(&t.command))
            .map(|t| (t.id.clone(), t.label.clone()))
            .collect()
    }

    /// Run a .NET build that compiles everything again and keeps what the
    /// source generators make, in `obj` where the compiler puts it. Without
    /// compiling again the compiler would not run, and write nothing.
    ///
    /// # Errors
    ///
    /// Why it does not run.
    pub fn build_with_generated(&mut self, task: &TaskId) -> Result<RunId, String> {
        if !self.generated_code.on {
            return Err(OFF.into());
        }
        if self.generated_code.building.is_some() {
            return Err("Such a build is running.".into());
        }
        if !self
            .builds_with_generated()
            .iter()
            .any(|(id, _)| id == task)
        {
            return Err("This is no build of a .NET project.".into());
        }
        let mut config = (self.task_config(task).cloned()).ok_or("This task is not there.")?;
        for argument in ["--no-incremental", "-p:EmitCompilerGeneratedFiles=true"] {
            if !config.extra_args.iter().any(|a| a == argument) {
                config.extra_args.push(argument.into());
            }
        }
        let run = self.run_task_config(config)?;
        self.generated_code.building = Some(run);
        Ok(run)
    }

    pub fn building_generated(&self) -> Option<RunId> {
        self.generated_code.building
    }

    /// Owner turn: look again when the build ended.
    pub(crate) fn generated_code_tick(&mut self) {
        let Some(run) = self.generated_code.building else {
            return;
        };
        if self.task_run(run).is_some_and(|r| !r.state.is_finished()) {
            return;
        }
        self.generated_code.building = None;
        if let Err(why) = self.look_for_generated() {
            log::info!("generated code after a build: {why}");
        }
    }

    /// Where a line of an open document came from, when the text records
    /// it: the file, if it is in an open folder, and the line there.
    ///
    /// # Errors
    ///
    /// Why there is no answer.
    pub fn generated_origin(&self, doc: DocumentId, line: u32) -> Result<(PathBuf, u32), String> {
        if !self.generated_code.on {
            return Err(OFF.into());
        }
        let doc = self.documents.get(&doc).ok_or("No document is open.")?;
        let name = doc.path.file_name().unwrap_or_default().to_string_lossy();
        if doc.text.len_bytes() > MAX_TEXT {
            return Err(format!("{name} is too large to read its lines."));
        }
        let lines = Lines::read(&doc.text.text(), &name);
        if lines.spans.is_empty() {
            return Err(format!("{name} does not record where its lines came from."));
        }
        let (file, there) = lines
            .origin(line)
            .ok_or("This line was written by the generator itself.")?;
        let file = &lines.files[file as usize];
        let path = self
            .resolve_generated(&doc.path, file)
            .ok_or_else(|| format!("It came from {file}, line {there}, which is not here."))?;
        Ok((path, there))
    }

    fn resolve_generated(&self, near: &Path, file: &str) -> Option<PathBuf> {
        let (root, _) = self.owner_root_respelled(near)?;
        let files = WorkspaceFs::open(root.root()).ok()?;
        let bases = near.ancestors().skip(1);
        bases
            .take_while(|b| b.starts_with(root.root()))
            .find_map(|base| {
                let joined = base.join(file);
                let plain = !joined.components().any(|c| c == Component::ParentDir);
                let rel = files.relative(&joined).ok().filter(|_| plain)?;
                matches!(files.check_file(&rel), Ok(true)).then(|| files.join(&rel))
            })
    }

    /// The lines of the listed files that came from a line of `path`, at
    /// most 100.
    pub fn generated_from(&self, path: &Path, line: u32) -> Vec<(PathBuf, u32)> {
        let Some(found) = &self.generated_code.found else {
            return Vec::new();
        };
        let mut out = Vec::new();
        for file in &found.files {
            for (i, name) in file.lines.files.iter().enumerate() {
                let same =
                    |(n, p): &(String, Option<PathBuf>)| n == name && p.as_deref() == Some(path);
                if file.inputs.iter().any(same) {
                    let lines = file.lines.made_from(i as u32, line, 100 - out.len());
                    out.extend(lines.into_iter().map(|l| (file.path.clone(), l)));
                }
            }
        }
        out
    }

    /// Ask the language server for the expansion of the macro at the caret.
    /// It opens in a tab; [`Ide::take_opened_generated`] says which.
    ///
    /// # Errors
    ///
    /// Why it is not asked.
    pub fn show_expansion(&mut self, id: DocumentId) -> Result<(), String> {
        if !self.generated_code.on {
            return Err(OFF.into());
        }
        let doc = self.documents.get(&id).ok_or("No document is open.")?;
        let p = doc.text.char_to_utf16(doc.selection.head);
        let position = lsp_types::Position::new(p.line, p.character);
        self.send_semantic(
            id,
            SemanticRequest::ExpandMacro { position },
            Purpose::Expansion,
        )
    }

    /// The server's answer: a document that nobody can edit.
    pub(crate) fn open_expansion(
        &mut self,
        id: DocumentId,
        line: u32,
        name: &str,
        text: String,
    ) -> Result<(), String> {
        let doc = self.documents.get(&id).ok_or("no document")?;
        let path = doc.path.clone();
        let (root, _) = self
            .owner_root_respelled(&path)
            .map(|(w, p)| (w.root().to_path_buf(), p))
            .ok_or("The file is outside the open folders.")?;
        let name = name.trim_end_matches('!');
        let file = path.file_name().unwrap_or_default().to_string_lossy();
        let title = format!("{name}! ({file}:{line})");
        let cut = text.ends_with("(expansion cut at 256 KiB)");
        let mut inspection = Inspection {
            kind: "Macro expansion".into(),
            summary: vec![
                ("Macro".into(), format!("{name}!")),
                ("Called at".into(), format!("{file}, line {line}")),
                ("Expanded by".into(), "the language server".into()),
            ],
            truncated: cut,
            ..Inspection::default()
        };
        inspection.documents.push(DocumentEntry {
            key: LISTING_KEY.into(),
            title: title.clone(),
            provenance: Provenance::Generated,
            tool: None,
        });
        let document = VirtualDocument {
            key: LISTING_KEY.into(),
            title: title.clone(),
            language: Some("rust".into()),
            text,
            provenance: Provenance::Generated,
            mappings: Vec::new(),
            unmapped: Some("the language server gives the text without its origins".into()),
            truncated: cut,
            addresses: Vec::new(),
        };
        let request = ListingRequest::new(EXPANSION, BuildProfile::Debug);
        let parts = self.parts(std::time::Instant::now());
        let (mut cx, artifacts) = (parts.cx, parts.artifacts);
        let made = (title, request, inspection, document);
        let id = artifacts.open_made(&mut cx, root, path, EXTENSION, made)?;
        self.generated_code.opened = Some(id);
        Ok(())
    }

    /// Show a C or C++ file after the preprocessor. The compiler runs, with
    /// the permission that each listing needs.
    ///
    /// # Errors
    ///
    /// Why it does not run.
    pub fn show_preprocessed(&mut self, path: &Path) -> Result<ArtifactId, String> {
        if !self.generated_code.on {
            return Err(OFF.into());
        }
        self.generate_listing(path, ide_generated_code::preprocessed())
    }

    /// The tab of an expansion that arrived since the last call.
    pub fn take_opened_generated(&mut self) -> Option<ArtifactId> {
        self.generated_code.opened.take()
    }
}
