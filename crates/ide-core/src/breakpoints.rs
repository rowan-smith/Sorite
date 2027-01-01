//! Breakpoints the person set, kept per workspace between sessions
//! (Phase 3 019): source breakpoints with a condition, hit count, log
//! message (logpoint) and on/off state, function breakpoints and the
//! exception filters chosen per debugger.
//!
//! The store owns them and saves them to `<config>/breakpoints.toml` on
//! each change (small, and only when the person changes something). The
//! debugger sends them to every live session; data breakpoints belong to a
//! session and are not kept. A damaged or newer file is reported and left
//! alone: nothing is saved over it.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

use ide_debug::{BreakpointOptions, FunctionBreakpoint, SourceBreakpoint};
use serde::{Deserialize, Serialize};

use crate::invalidations::Invalidation;
use crate::subsystem::{Cx, Subsystem};

/// File format version this build writes.
pub const FORMAT: u32 = 1;
/// Workspaces remembered, most recent first.
pub const MAX_WORKSPACES: usize = 32;
/// Source breakpoints per workspace.
pub const MAX_BREAKPOINTS: usize = 4_096;
/// Largest file read.
pub(crate) const MAX_FILE_BYTES: u64 = 2 * 1024 * 1024;

/// A source breakpoint as the person set it.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct BreakpointEntry {
    pub options: BreakpointOptions,
    /// Off: kept and shown, not sent to debuggers.
    pub enabled: bool,
}

#[derive(Debug, Default, Serialize, Deserialize)]
struct File {
    #[serde(default)]
    version: u32,
    #[serde(default, rename = "workspace")]
    workspaces: Vec<Workspace>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
struct Workspace {
    root: PathBuf,
    #[serde(default, rename = "breakpoint")]
    breakpoints: Vec<SavedBreakpoint>,
    #[serde(default, rename = "function")]
    functions: Vec<FunctionBreakpoint>,
    /// Exception filters turned on, per debugger (adapter id).
    #[serde(default)]
    exception_filters: BTreeMap<String, Vec<String>>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct SavedBreakpoint {
    /// Relative to the workspace's first folder when inside it.
    path: PathBuf,
    line: u32,
    #[serde(flatten)]
    options: BreakpointOptions,
    #[serde(default = "yes", skip_serializing_if = "is_true")]
    enabled: bool,
}

fn yes() -> bool {
    true
}

fn is_true(b: &bool) -> bool {
    *b
}

/// The store (an [`Ide`](crate::Ide) subsystem).
#[derive(Debug)]
pub(crate) struct BreakpointStore {
    path: PathBuf,
    file: File,
    /// The file could not be read or is newer: never written over.
    read_only: bool,
    /// The workspace's first folder, keying its entry.
    primary: Option<PathBuf>,
    /// Lines per file, for drawing gutters.
    pub(crate) lines: BTreeMap<PathBuf, BTreeSet<u32>>,
    pub(crate) entries: BTreeMap<(PathBuf, u32), BreakpointEntry>,
    pub(crate) functions: Vec<FunctionBreakpoint>,
    pub(crate) exception_filters: BTreeMap<String, Vec<String>>,
    /// Problems reading or writing the file, newest last (bounded).
    pub(crate) problems: Vec<String>,
}

impl BreakpointStore {
    pub(crate) fn new(paths: &crate::config::ConfigPaths) -> Self {
        Self {
            path: paths.breakpoints(),
            file: File::default(),
            read_only: false,
            primary: None,
            lines: BTreeMap::new(),
            entries: BTreeMap::new(),
            functions: Vec::new(),
            exception_filters: BTreeMap::new(),
            problems: Vec::new(),
        }
    }

    fn problem(&mut self, text: String) {
        log::warn!("breakpoints: {text}");
        // The same failure with every change is one problem.
        self.problems.retain(|p| *p != text);
        self.problems.push(text);
        if self.problems.len() > 8 {
            self.problems.remove(0);
        }
    }

    /// Read the file and take the entry of `primary`.
    fn load(&mut self, primary: Option<PathBuf>) {
        self.primary = primary;
        self.lines.clear();
        self.entries.clear();
        self.functions.clear();
        self.exception_filters.clear();
        self.read_only = false;
        self.file = match read_small(&self.path) {
            Ok(None) => File::default(),
            Ok(Some(text)) => match toml::from_str::<File>(&text) {
                Ok(file) if file.version > FORMAT => {
                    self.read_only = true;
                    self.problem(format!(
                        "{} was written by a newer version (format {}); breakpoints are not saved",
                        self.path.display(),
                        file.version
                    ));
                    file
                }
                Ok(file) => file,
                Err(e) => {
                    self.read_only = true;
                    self.problem(format!(
                        "{} could not be read ({}); breakpoints are not saved",
                        self.path.display(),
                        e.message()
                    ));
                    File::default()
                }
            },
            Err(e) => {
                self.read_only = true;
                self.problem(e);
                File::default()
            }
        };
        let Some(root) = self.primary.clone() else {
            return;
        };
        let Some(saved) = self
            .file
            .workspaces
            .iter()
            .find(|w| w.root == root)
            .cloned()
        else {
            return;
        };
        for b in saved.breakpoints.into_iter().take(MAX_BREAKPOINTS) {
            let Ok(options) = b.options.normalized() else {
                continue;
            };
            if b.line == 0 {
                continue;
            }
            let path = if b.path.is_absolute() {
                b.path
            } else {
                root.join(b.path)
            };
            self.lines.entry(path.clone()).or_default().insert(b.line);
            self.entries.insert(
                (path, b.line),
                BreakpointEntry {
                    options,
                    enabled: b.enabled,
                },
            );
        }
        self.functions = saved
            .functions
            .into_iter()
            .filter(|f| f.check().is_ok())
            .take(ide_debug::breakpoints::MAX_FUNCTION_BREAKPOINTS)
            .collect();
        self.exception_filters = saved.exception_filters;
    }

    /// Write the workspace's entry (most recent first).
    pub(crate) fn save(&mut self) {
        let Some(root) = self.primary.clone() else {
            return;
        };
        if self.read_only {
            return;
        }
        let workspace = Workspace {
            root: root.clone(),
            breakpoints: self
                .entries
                .iter()
                .map(|((path, line), entry)| SavedBreakpoint {
                    path: path
                        .strip_prefix(&root)
                        .map(Path::to_path_buf)
                        .unwrap_or_else(|_| path.clone()),
                    line: *line,
                    options: entry.options.clone(),
                    enabled: entry.enabled,
                })
                .collect(),
            functions: self.functions.clone(),
            exception_filters: self.exception_filters.clone(),
        };
        self.file.version = FORMAT;
        self.file.workspaces.retain(|w| w.root != root);
        let empty = workspace.breakpoints.is_empty()
            && workspace.functions.is_empty()
            && workspace.exception_filters.is_empty();
        if !empty {
            self.file.workspaces.insert(0, workspace);
        }
        self.file.workspaces.truncate(MAX_WORKSPACES);
        let text = match toml::to_string(&self.file) {
            Ok(text) => text,
            Err(e) => return self.problem(format!("breakpoints could not be saved: {e}")),
        };
        if let Err(e) = crate::config::write_config_file(&self.path, &text) {
            self.problem(format!("breakpoints could not be saved: {e}"));
        }
    }

    /// What the debugger sends for `path`: enabled breakpoints with options.
    pub(crate) fn source(&self, path: &Path) -> Vec<SourceBreakpoint> {
        self.lines
            .get(path)
            .into_iter()
            .flatten()
            .filter_map(|&line| {
                let entry = self.entries.get(&(path.to_path_buf(), line))?;
                entry.enabled.then(|| SourceBreakpoint {
                    line,
                    options: entry.options.clone(),
                })
            })
            .collect()
    }

    /// Every file's enabled breakpoints.
    pub(crate) fn sources(&self) -> BTreeMap<PathBuf, Vec<SourceBreakpoint>> {
        self.lines
            .keys()
            .map(|path| (path.clone(), self.source(path)))
            .filter(|(_, specs)| !specs.is_empty())
            .collect()
    }

    pub(crate) fn count(&self) -> usize {
        self.entries.len()
    }
}

impl Subsystem for BreakpointStore {
    fn roots_changed(&mut self, cx: &mut Cx<'_>) {
        let primary = cx.root_paths().into_iter().next();
        if primary != self.primary {
            self.load(primary);
            cx.mark(Invalidation::Debug);
        }
    }
}

/// A file's text, `None` when it does not exist; bounded, never a link.
pub(crate) fn read_small(path: &Path) -> Result<Option<String>, String> {
    match std::fs::symlink_metadata(path) {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(e) => return Err(format!("{}: {e}", path.display())),
        Ok(meta) if meta.file_type().is_symlink() => {
            return Err(format!("{} is a link; it is not read", path.display()));
        }
        Ok(meta) if meta.len() > MAX_FILE_BYTES => {
            return Err(format!("{} is too large; it is not read", path.display()));
        }
        Ok(_) => {}
    }
    std::fs::read_to_string(path)
        .map(Some)
        .map_err(|e| format!("{}: {e}", path.display()))
}
