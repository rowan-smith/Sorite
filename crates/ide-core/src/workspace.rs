//! Workspaces and the lazily loaded file tree.
//!
//! Opening a workspace reads only the root directory. Subdirectories are
//! read when expanded. File contents are never read by the tree. Directory
//! symlinks are listed but not followed if they point back into one of their
//! own ancestors (a cycle).

use std::collections::BTreeSet;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use crate::trust::TrustState;

/// Directory names hidden by default in every profile.
pub const DEFAULT_EXCLUDED_DIRS: &[&str] = &[
    ".git",
    ".hg",
    ".svn",
    "node_modules",
    "__pycache__",
    ".venv",
];

/// Entries shown per directory; the rest are summarised.
pub const MAX_ENTRIES_PER_DIR: usize = 5_000;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct NodeId(usize);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NodeKind {
    File,
    Directory,
}

#[derive(Debug, Clone)]
pub struct FileNode {
    pub path: PathBuf,
    pub name: String,
    pub kind: NodeKind,
    pub is_symlink: bool,
    pub depth: usize,
    /// `None` until the directory has been read.
    pub children: Option<Vec<NodeId>>,
    /// Entries not shown because of [`MAX_ENTRIES_PER_DIR`].
    pub omitted: usize,
    /// Why the directory could not be read or followed.
    pub error: Option<String>,
    /// A background read of this directory is in progress.
    pub loading: bool,
    /// Ignored by Git rules and not tracked (shown, marked). Decided by
    /// the shared [`crate::exclusions::Exclusions`] when the listing is
    /// read.
    pub ignored: bool,
}

#[derive(Debug)]
pub struct FileTree {
    nodes: Vec<FileNode>,
    excluded: BTreeSet<String>,
    /// The shared ignore service; without one nothing is marked ignored.
    exclusions: Option<crate::exclusions::Exclusions>,
    /// Nodes taken out of the tree by refreshes (left in the arena).
    detached: usize,
    /// Bumped by [`FileTree::reload`], so listings started before are
    /// recognised and dropped.
    epoch: u64,
    /// Bumped whenever a listing is stored or the tree is reset.
    version: u64,
}

/// A directory read requested by [`FileTree::begin_expand`]. Run
/// [`ExpandJob::run`] anywhere (it only reads the file system) and hand the
/// result to [`FileTree::finish_expand`].
#[derive(Debug, Clone)]
pub struct ExpandJob {
    pub node: NodeId,
    epoch: u64,
    path: PathBuf,
    depth: usize,
    excluded: BTreeSet<String>,
    exclusions: Option<crate::exclusions::Exclusions>,
    /// Re-read a loaded folder (the watcher saw a change): children that
    /// are still there keep their ids and loaded folders.
    refresh: bool,
}

/// Result of [`ExpandJob::run`].
pub type Listing = Result<(Vec<FileNode>, usize), String>;

impl ExpandJob {
    /// The folder it reads.
    pub fn node(&self) -> NodeId {
        self.node
    }

    pub fn run(&self) -> Listing {
        list_directory(
            &self.path,
            self.depth,
            &self.excluded,
            self.exclusions.as_ref(),
        )
    }
}

impl FileTree {
    fn new(root: &Path, excluded: BTreeSet<String>) -> Self {
        let name = root.file_name().map_or_else(
            || root.display().to_string(),
            |n| n.to_string_lossy().into_owned(),
        );
        Self {
            nodes: vec![FileNode {
                path: root.to_path_buf(),
                name,
                kind: NodeKind::Directory,
                is_symlink: false,
                depth: 0,
                children: None,
                omitted: 0,
                error: None,
                loading: false,
                ignored: false,
            }],
            excluded,
            exclusions: None,
            detached: 0,
            epoch: 0,
            version: 0,
        }
    }

    /// Folder names hidden in the explorer (and skipped by search).
    pub fn excluded(&self) -> &BTreeSet<String> {
        &self.excluded
    }

    /// Use the shared ignore service to mark ignored entries in listings
    /// read from now on.
    pub fn set_exclusions(&mut self, exclusions: crate::exclusions::Exclusions) {
        self.exclusions = Some(exclusions);
    }

    /// Mark every loaded entry again (rules or the index changed).
    pub fn remark_ignored(&mut self) {
        let Some(exclusions) = &self.exclusions else {
            return;
        };
        let mut changed = false;
        for node in self.nodes.iter_mut().skip(1) {
            let ignored = exclusions
                .status(&node.path, node.kind == NodeKind::Directory)
                .ignored();
            changed |= node.ignored != ignored;
            node.ignored = ignored;
        }
        if changed {
            self.version += 1;
        }
    }

    pub fn root(&self) -> NodeId {
        NodeId(0)
    }

    pub fn node(&self, id: NodeId) -> &FileNode {
        &self.nodes[id.0]
    }

    /// Changes with every stored listing and every reset, so a view can
    /// tell cheaply whether to read the tree again.
    pub fn version(&self) -> u64 {
        self.version
    }

    /// Number of nodes loaded so far (instrumentation).
    pub fn loaded_nodes(&self) -> usize {
        self.nodes.len()
    }

    /// Read a directory's entries if not already loaded. Errors are stored
    /// on the node and also returned.
    pub fn expand(&mut self, id: NodeId) -> Result<(), String> {
        let node = &self.nodes[id.0];
        if node.kind != NodeKind::Directory || node.children.is_some() {
            return node.error.clone().map_or(Ok(()), Err);
        }
        let result = list_directory(
            &node.path,
            node.depth + 1,
            &self.excluded,
            self.exclusions.as_ref(),
        );
        self.store_listing(id, result)
    }

    /// Mark a directory as loading and describe the read, unless it is
    /// already loaded or loading.
    pub fn begin_expand(&mut self, id: NodeId) -> Option<ExpandJob> {
        let node = self.nodes.get_mut(id.0)?;
        if node.kind != NodeKind::Directory
            || node.children.is_some()
            || node.loading
            // No longer part of the tree.
            || node.path.as_os_str().is_empty()
        {
            return None;
        }
        node.loading = true;
        Some(ExpandJob {
            node: id,
            epoch: self.epoch,
            path: node.path.clone(),
            depth: node.depth + 1,
            excluded: self.excluded.clone(),
            exclusions: self.exclusions.clone(),
            refresh: false,
        })
    }

    /// Describe a re-read of a loaded folder. `None` if it is not loaded
    /// (it is read when expanded) or no longer part of the tree.
    pub fn begin_refresh(&mut self, id: NodeId) -> Option<ExpandJob> {
        let node = self.nodes.get(id.0)?;
        if node.kind != NodeKind::Directory
            || node.children.is_none()
            || node.path.as_os_str().is_empty()
        {
            return None;
        }
        Some(ExpandJob {
            node: id,
            epoch: self.epoch,
            path: node.path.clone(),
            depth: node.depth + 1,
            excluded: self.excluded.clone(),
            exclusions: self.exclusions.clone(),
            refresh: true,
        })
    }

    /// Loaded or loading folders still in the tree (the watcher's
    /// subscriptions).
    pub fn loaded_folders(&self) -> impl Iterator<Item = (NodeId, &FileNode)> {
        self.nodes.iter().enumerate().filter_map(|(i, n)| {
            (n.kind == NodeKind::Directory
                && (n.children.is_some() || n.loading)
                && !n.path.as_os_str().is_empty())
            .then_some((NodeId(i), n))
        })
    }

    fn store_refresh(&mut self, id: NodeId, result: Listing) {
        self.version += 1;
        let old = self.nodes[id.0].children.take().unwrap_or_default();
        let mut by_name: std::collections::HashMap<String, NodeId> = old
            .iter()
            .map(|c| (self.nodes[c.0].name.clone(), *c))
            .collect();
        match result {
            Ok((children, omitted)) => {
                let mut ids = Vec::with_capacity(children.len());
                for child in children {
                    match by_name.remove(&child.name) {
                        Some(existing)
                            if self.nodes[existing.0].kind == child.kind
                                && self.nodes[existing.0].is_symlink == child.is_symlink =>
                        {
                            self.nodes[existing.0].ignored = child.ignored;
                            ids.push(existing);
                        }
                        other => {
                            if let Some(replaced) = other {
                                self.detach(replaced);
                            }
                            ids.push(NodeId(self.nodes.len()));
                            self.nodes.push(child);
                        }
                    }
                }
                let node = &mut self.nodes[id.0];
                node.children = Some(ids);
                node.omitted = omitted;
                node.error = None;
            }
            Err(message) => {
                let node = &mut self.nodes[id.0];
                node.children = Some(Vec::new());
                node.error = Some(message);
            }
        }
        for (_, gone) in by_name {
            self.detach(gone);
        }
        // Detached nodes stay in the arena (ids must not move); start
        // afresh if they come to dominate it.
        if self.detached > 4096 && self.detached * 2 > self.nodes.len() {
            self.reset();
        }
    }

    /// Take a node and everything loaded below it out of the tree.
    fn detach(&mut self, id: NodeId) {
        let mut stack = vec![id];
        while let Some(id) = stack.pop() {
            let node = &mut self.nodes[id.0];
            node.path = PathBuf::new();
            node.loading = false;
            if let Some(children) = node.children.take() {
                stack.extend(children);
            }
            self.detached += 1;
        }
    }

    /// Store a listing produced by [`ExpandJob::run`]. Returns `false` if
    /// the tree was reloaded since the job started (the listing is dropped).
    pub fn finish_expand(&mut self, job: &ExpandJob, listing: Listing) -> bool {
        if job.epoch != self.epoch || job.node.0 >= self.nodes.len() {
            return false;
        }
        if !job.refresh {
            self.nodes[job.node.0].loading = false;
        }
        if job.refresh {
            if self.nodes[job.node.0].children.is_none()
                || self.nodes[job.node.0].path.as_os_str().is_empty()
            {
                return false;
            }
            self.store_refresh(job.node, listing);
            return true;
        }
        if self.nodes[job.node.0].children.is_some() {
            return false;
        }
        let _ = self.store_listing(job.node, listing);
        true
    }

    /// Forget a job that will not run; the directory can be requested again.
    pub fn cancel_expand(&mut self, job: &ExpandJob) {
        if job.epoch == self.epoch
            && let Some(node) = self.nodes.get_mut(job.node.0)
        {
            node.loading = false;
        }
    }

    /// Discard every loaded listing without reading anything; follow with
    /// [`FileTree::begin_expand`] of the root.
    pub fn reset(&mut self) {
        self.epoch += 1;
        self.version += 1;
        self.detached = 0;
        self.nodes.truncate(1);
        let root = &mut self.nodes[0];
        root.children = None;
        root.error = None;
        root.omitted = 0;
        root.loading = false;
    }

    fn store_listing(&mut self, id: NodeId, result: Listing) -> Result<(), String> {
        self.version += 1;
        match result {
            Ok((children, omitted)) => {
                let first = self.nodes.len();
                self.nodes.extend(children);
                let ids = (first..self.nodes.len()).map(NodeId).collect();
                let node = &mut self.nodes[id.0];
                node.children = Some(ids);
                node.omitted = omitted;
                Ok(())
            }
            Err(message) => {
                let node = &mut self.nodes[id.0];
                node.children = Some(Vec::new());
                node.error = Some(message.clone());
                Err(message)
            }
        }
    }

    /// Discard every loaded listing and re-read the root. Callers re-expand
    /// the directories they show (the explorer keys expansion by path).
    pub fn reload(&mut self) -> Result<(), String> {
        self.reset();
        self.expand(NodeId(0))
    }

    /// Find a loaded node by path (detached nodes have no path).
    pub fn find(&self, path: &Path) -> Option<NodeId> {
        if path.as_os_str().is_empty() {
            return None;
        }
        self.nodes.iter().position(|n| n.path == path).map(NodeId)
    }
}

/// Read one directory: entries sorted (directories first), excluded names
/// skipped, at most [`MAX_ENTRIES_PER_DIR`] returned plus the count omitted.
fn list_directory(
    dir: &Path,
    depth: usize,
    excluded: &BTreeSet<String>,
    exclusions: Option<&crate::exclusions::Exclusions>,
) -> Listing {
    if let Some(cycle) = symlink_cycle(dir) {
        return Err(format!(
            "not followed: symlink loops back to {}",
            cycle.display()
        ));
    }
    let entries = fs::read_dir(dir).map_err(|err| describe_io(&err))?;
    let mut children = Vec::new();
    for entry in entries {
        let Ok(entry) = entry else { continue };
        let name = entry.file_name().to_string_lossy().into_owned();
        let Ok(file_type) = entry.file_type() else {
            continue;
        };
        let is_symlink = file_type.is_symlink();
        // Follow the link to learn whether it is a directory; broken links show as files.
        let is_dir = if is_symlink {
            fs::metadata(entry.path()).is_ok_and(|m| m.is_dir())
        } else {
            file_type.is_dir()
        };
        if is_dir && excluded.contains(&name) {
            continue;
        }
        let path = entry.path();
        let ignored = exclusions.is_some_and(|e| e.status(&path, is_dir).ignored());
        children.push(FileNode {
            ignored,
            path,
            name,
            kind: if is_dir {
                NodeKind::Directory
            } else {
                NodeKind::File
            },
            is_symlink,
            depth,
            children: None,
            omitted: 0,
            error: None,
            loading: false,
        });
    }
    children.sort_by(|a, b| {
        (a.kind != NodeKind::Directory)
            .cmp(&(b.kind != NodeKind::Directory))
            .then_with(|| a.name.to_lowercase().cmp(&b.name.to_lowercase()))
            .then_with(|| a.name.cmp(&b.name))
    });
    let omitted = children.len().saturating_sub(MAX_ENTRIES_PER_DIR);
    children.truncate(MAX_ENTRIES_PER_DIR);
    Ok((children, omitted))
}

/// If `dir` resolves to one of its own ancestors, return that ancestor.
fn symlink_cycle(dir: &Path) -> Option<PathBuf> {
    let canonical = fs::canonicalize(dir).ok()?;
    dir.ancestors()
        .skip(1)
        .filter_map(|a| fs::canonicalize(a).ok())
        .find(|a| *a == canonical)
}

/// `fs::canonicalize` without the Windows verbatim prefix (`\\?\C:\…`)
/// when the plain form is equivalent, so paths display normally and match
/// paths typed by users. On other platforms this is `fs::canonicalize`.
pub fn canonicalize(path: &Path) -> io::Result<PathBuf> {
    let canonical = fs::canonicalize(path)?;
    #[cfg(windows)]
    {
        if let Some(text) = canonical.to_str()
            && let Some(rest) = text.strip_prefix(r"\\?\")
            && rest.as_bytes().get(1) == Some(&b':')
            && rest.len() < 260
        {
            return Ok(PathBuf::from(rest));
        }
    }
    Ok(canonical)
}

fn describe_io(err: &io::Error) -> String {
    match err.kind() {
        io::ErrorKind::PermissionDenied => "permission denied".into(),
        io::ErrorKind::NotFound => "no longer exists".into(),
        _ => err.to_string(),
    }
}

#[derive(Debug, thiserror::Error)]
pub enum WorkspaceError {
    #[error("{path} is not a directory")]
    NotADirectory { path: PathBuf },
    #[error("cannot open {path}: {message}")]
    Unreadable { path: PathBuf, message: String },
}

/// A workspace root's identity within one session. Stable while the root
/// stays in the workspace (reordering keeps it); a root removed and added
/// again gets a new one. Across sessions a root is identified by its
/// canonical path.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, serde::Serialize)]
#[serde(transparent)]
pub struct RootId(pub u64);

/// One root folder of the workspace. Identity is the canonical root path;
/// UI state such as the selected tree node lives in the UI.
#[derive(Debug)]
pub struct Workspace {
    root: PathBuf,
    trust: TrustState,
    pub tree: FileTree,
    id: RootId,
    /// Unique among the roots: the folder name, or a saved name, with a
    /// number added when two roots would share it.
    label: String,
    /// Bumped whenever a permission decision that applies to this root
    /// changes; authorisations carry it ([`crate::Authorization`]).
    epoch: u64,
}

/// The root that owns `path` among `roots`: the deepest root containing it
/// (paths and roots canonical). Overlapping roots therefore never share a
/// file: a file in a nested root belongs to the nested root.
pub fn owner_index<'a>(roots: impl IntoIterator<Item = &'a Path>, path: &Path) -> Option<usize> {
    roots
        .into_iter()
        .enumerate()
        .filter(|(_, root)| path.starts_with(root))
        .max_by_key(|(_, root)| root.components().count())
        .map(|(i, _)| i)
}

/// `path` spelled under the canonical roots it belongs to. Roots are held
/// canonical (macOS `/private/var`, Windows long names and drive form), while
/// callers may pass another spelling of the same folder (`/var/...`,
/// `C:\\Users\\RUNNER~1\\...`). A path already under a root is returned as
/// is; otherwise its ancestors are canonicalised shortest first and the first
/// one under a root re-spells the path, the rest staying lexical (so links
/// inside the workspace are not followed).
pub fn respell_under<'a>(
    roots: impl IntoIterator<Item = &'a Path> + Clone,
    path: &Path,
) -> Option<PathBuf> {
    if owner_index(roots.clone(), path).is_some() {
        return Some(path.to_path_buf());
    }
    if !path.is_absolute() {
        return None;
    }
    let mut ancestors: Vec<&Path> = path.ancestors().collect();
    ancestors.reverse();
    ancestors.into_iter().find_map(|a| {
        let canonical = canonicalize(a).ok()?;
        owner_index(roots.clone(), &canonical)?;
        Some(canonical.join(path.strip_prefix(a).ok()?))
    })
}

impl Workspace {
    pub fn open(
        path: &Path,
        trust: impl FnOnce(&Path) -> TrustState,
        extra_excludes: &[String],
    ) -> Result<Self, WorkspaceError> {
        let root = canonicalize(path).map_err(|err| WorkspaceError::Unreadable {
            path: path.to_path_buf(),
            message: describe_io(&err),
        })?;
        if !root.is_dir() {
            return Err(WorkspaceError::NotADirectory { path: root });
        }
        let excluded = DEFAULT_EXCLUDED_DIRS
            .iter()
            .map(|s| (*s).to_owned())
            .chain(extra_excludes.iter().cloned())
            .collect();
        let mut tree = FileTree::new(&root, excluded);
        let root_id = tree.root();
        tree.expand(root_id)
            .map_err(|message| WorkspaceError::Unreadable {
                path: root.clone(),
                message,
            })?;
        let label = tree.node(tree.root()).name.clone();
        Ok(Self {
            trust: trust(&root),
            root,
            tree,
            id: RootId(0),
            label,
            epoch: 0,
        })
    }

    /// A root whose folder (canonical, checked by the caller) is not read
    /// yet: its listing is loaded in the background.
    pub(crate) fn unlisted(
        canonical: PathBuf,
        trust: TrustState,
        extra_excludes: &[String],
    ) -> Self {
        let excluded = DEFAULT_EXCLUDED_DIRS
            .iter()
            .map(|s| (*s).to_owned())
            .chain(extra_excludes.iter().cloned())
            .collect();
        let tree = FileTree::new(&canonical, excluded);
        let label = tree.node(tree.root()).name.clone();
        Self {
            trust,
            root: canonical,
            tree,
            id: RootId(0),
            label,
            epoch: 0,
        }
    }

    pub fn root(&self) -> &Path {
        &self.root
    }

    pub fn name(&self) -> &str {
        &self.tree.node(self.tree.root()).name
    }

    pub fn id(&self) -> RootId {
        self.id
    }

    pub(crate) fn set_id(&mut self, id: RootId) {
        self.id = id;
    }

    /// Unique display name among the workspace's roots.
    pub fn label(&self) -> &str {
        &self.label
    }

    pub(crate) fn set_label(&mut self, label: String) {
        self.label = label;
    }

    /// Permission epoch of this root.
    pub fn epoch(&self) -> u64 {
        self.epoch
    }

    pub(crate) fn bump_epoch(&mut self) {
        self.epoch += 1;
    }

    pub fn trust(&self) -> TrustState {
        self.trust
    }

    pub(crate) fn set_trust(&mut self, trust: TrustState) {
        self.trust = trust;
    }

    /// Whether `path` is inside this workspace (after resolving symlinks).
    pub fn contains(&self, path: &Path) -> bool {
        canonicalize(path).is_ok_and(|p| p.starts_with(&self.root))
    }

    /// Path relative to the root for display, or the full path if outside.
    pub fn display_path(&self, path: &Path) -> String {
        path.strip_prefix(&self.root)
            .map_or_else(|_| path.display().to_string(), |p| p.display().to_string())
    }
}

/// File name suffix of saved multi-root workspace definitions.
pub const DEFINITION_SUFFIX: &str = ".sorite-workspace";
/// Largest definition file read.
pub const MAX_DEFINITION_BYTES: u64 = 64 * 1024;
/// Most roots in one workspace.
pub const MAX_ROOTS: usize = 64;
/// Format version written by this build.
const DEFINITION_VERSION: u32 = 1;

/// A saved multi-root workspace: an ordered list of root folders, stored
/// in a small TOML file the user chooses (`*.sorite-workspace`). It holds
/// no trust or sharing decisions: those stay in the user's own settings,
/// so a definition from a repository can never grant itself anything.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct WorkspaceDefinition {
    pub version: u32,
    #[serde(default)]
    pub roots: Vec<DefinitionRoot>,
}

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DefinitionRoot {
    /// Relative to the definition file's folder, or absolute.
    pub path: PathBuf,
    /// Display name; the folder name when absent.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
}

/// Why a definition could not be read or written. Nothing is changed.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum DefinitionError {
    #[error("cannot read {path}: {message}")]
    Unreadable { path: PathBuf, message: String },
    #[error("{path} is not a valid workspace file: {message}")]
    Invalid { path: PathBuf, message: String },
    #[error("cannot save {path}: {message}")]
    Unwritable { path: PathBuf, message: String },
}

impl WorkspaceDefinition {
    /// The roots, in order, for folders `folders` (canonical), written
    /// relative to `file`'s folder where they are inside it.
    pub fn for_roots<'a>(
        file: &Path,
        roots: impl IntoIterator<Item = (&'a Path, Option<&'a str>)>,
    ) -> Self {
        let base = file.parent().unwrap_or(Path::new(""));
        let base = canonicalize(base).unwrap_or_else(|_| base.to_path_buf());
        Self {
            version: DEFINITION_VERSION,
            roots: roots
                .into_iter()
                .map(|(root, name)| DefinitionRoot {
                    path: match root.strip_prefix(&base) {
                        Ok(rel) if rel.as_os_str().is_empty() => PathBuf::from("."),
                        Ok(rel) => rel.to_path_buf(),
                        Err(_) => root.to_path_buf(),
                    },
                    name: name.map(str::to_owned),
                })
                .collect(),
        }
    }

    /// Read and check `file` (bounded). Root folders are not opened here.
    pub fn load(file: &Path) -> Result<Self, DefinitionError> {
        use std::io::Read;
        let unreadable = |message: String| DefinitionError::Unreadable {
            path: file.to_path_buf(),
            message,
        };
        let invalid = |message: String| DefinitionError::Invalid {
            path: file.to_path_buf(),
            message,
        };
        let handle = fs::File::open(file).map_err(|e| unreadable(describe_io(&e)))?;
        let meta = handle.metadata().map_err(|e| unreadable(describe_io(&e)))?;
        if !meta.is_file() {
            return Err(invalid("not a file".into()));
        }
        let mut bytes = Vec::new();
        handle
            .take(MAX_DEFINITION_BYTES + 1)
            .read_to_end(&mut bytes)
            .map_err(|e| unreadable(describe_io(&e)))?;
        if bytes.len() as u64 > MAX_DEFINITION_BYTES {
            return Err(invalid(format!(
                "larger than {} KiB",
                MAX_DEFINITION_BYTES / 1024
            )));
        }
        let text = String::from_utf8(bytes).map_err(|_| invalid("not UTF-8 text".into()))?;
        let definition: Self =
            toml::from_str(&text).map_err(|e| invalid(e.message().to_owned()))?;
        if definition.version != DEFINITION_VERSION {
            return Err(invalid(format!(
                "format version {} is not supported (expected {DEFINITION_VERSION})",
                definition.version
            )));
        }
        if definition.roots.is_empty() {
            return Err(invalid("it lists no folders".into()));
        }
        if definition.roots.len() > MAX_ROOTS {
            return Err(invalid(format!("more than {MAX_ROOTS} folders")));
        }
        for root in &definition.roots {
            if root.path.as_os_str().is_empty() {
                return Err(invalid("a folder path is empty".into()));
            }
            if root
                .name
                .as_deref()
                .is_some_and(|n| n.trim().is_empty() || n.len() > 128 || n.contains(['/', '\\']))
            {
                return Err(invalid(
                    "a folder name is empty, too long or has a slash".into(),
                ));
            }
        }
        Ok(definition)
    }

    /// The root folders as paths (not canonicalised), relative ones joined
    /// to `file`'s folder.
    pub fn resolve(&self, file: &Path) -> Vec<(PathBuf, Option<String>)> {
        let base = file.parent().unwrap_or(Path::new(""));
        self.roots
            .iter()
            .map(|r| {
                let path = if r.path.is_absolute() {
                    r.path.clone()
                } else {
                    base.join(&r.path)
                };
                (path, r.name.clone())
            })
            .collect()
    }

    /// Write the definition to `file` atomically.
    pub fn save(&self, file: &Path) -> Result<(), DefinitionError> {
        let text = toml::to_string_pretty(self).map_err(|e| DefinitionError::Unwritable {
            path: file.to_path_buf(),
            message: e.to_string(),
        })?;
        let text = format!(
            "# Sorite workspace: the folders below open together. Trust and sharing\n\
             # decisions are never stored here.\n{text}"
        );
        crate::config::write_config_file(file, &text).map_err(|e| DefinitionError::Unwritable {
            path: file.to_path_buf(),
            message: e.to_string(),
        })
    }
}

/// Unique labels for roots named `names`, in order: a repeated name gets
/// " (2)", " (3)" and so on.
pub fn unique_labels<'a>(names: impl IntoIterator<Item = &'a str>) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for name in names {
        let base = if name.is_empty() { "root" } else { name };
        let mut label = base.to_owned();
        let mut n = 2;
        while out.contains(&label) {
            label = format!("{base} ({n})");
            n += 1;
        }
        out.push(label);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn deepest_root_owns_a_path() {
        let roots = [
            PathBuf::from("/w/a"),
            PathBuf::from("/w/a/nested"),
            PathBuf::from("/x"),
        ];
        let owner = |p: &str| owner_index(roots.iter().map(PathBuf::as_path), Path::new(p));
        assert_eq!(owner("/w/a/f.rs"), Some(0));
        assert_eq!(owner("/w/a/nested/f.rs"), Some(1));
        assert_eq!(owner("/w/a/nested"), Some(1));
        assert_eq!(owner("/w/a/nestedx/f.rs"), Some(0), "component-wise prefix");
        assert_eq!(owner("/x/y"), Some(2));
        assert_eq!(owner("/elsewhere"), None);
    }

    #[test]
    fn labels_are_unique() {
        assert_eq!(
            unique_labels(["app", "lib", "app", "", "app"]),
            ["app", "lib", "app (2)", "root", "app (3)"]
        );
    }

    #[test]
    fn definitions_round_trip_and_reject_damage() {
        let dir = tempfile::tempdir().unwrap();
        let base = canonicalize(dir.path()).unwrap();
        fs::create_dir_all(base.join("app")).unwrap();
        let other = tempfile::tempdir().unwrap();
        let other = canonicalize(other.path()).unwrap();
        let file = base.join("team.sorite-workspace");
        let definition = WorkspaceDefinition::for_roots(
            &file,
            [
                (base.join("app").as_path(), None),
                (other.as_path(), Some("shared")),
            ],
        );
        assert_eq!(definition.roots[0].path, PathBuf::from("app"));
        assert_eq!(definition.roots[1].path, other);
        definition.save(&file).unwrap();
        let loaded = WorkspaceDefinition::load(&file).unwrap();
        assert_eq!(loaded, definition);
        assert_eq!(
            loaded.resolve(&file),
            [
                (base.join("app"), None),
                (other.clone(), Some("shared".to_owned()))
            ]
        );

        for (text, why) in [
            ("version = 1\n", "no folders"),
            ("version = 2\n[[roots]]\npath = \"a\"\n", "version"),
            (
                "version = 1\n[[roots]]\npath = \"a\"\ntrusted = true\n",
                "unknown",
            ),
            ("version = 1\n[[roots]]\npath = \"\"\n", "empty"),
            (
                "version = 1\n[[roots]]\npath = \"a\"\nname = \"x/y\"\n",
                "slash",
            ),
            ("version = [", "syntax"),
        ] {
            fs::write(&file, text).unwrap();
            assert!(
                matches!(
                    WorkspaceDefinition::load(&file),
                    Err(DefinitionError::Invalid { .. })
                ),
                "{why}"
            );
        }
        fs::write(&file, vec![b'#'; MAX_DEFINITION_BYTES as usize + 1]).unwrap();
        assert!(matches!(
            WorkspaceDefinition::load(&file),
            Err(DefinitionError::Invalid { .. })
        ));
        let many: String = std::iter::once("version = 1\n".to_owned())
            .chain((0..=MAX_ROOTS).map(|i| format!("[[roots]]\npath = \"r{i}\"\n")))
            .collect();
        fs::write(&file, many).unwrap();
        assert!(WorkspaceDefinition::load(&file).is_err());
        assert!(matches!(
            WorkspaceDefinition::load(&base.join("missing.sorite-workspace")),
            Err(DefinitionError::Unreadable { .. })
        ));
    }

    fn names(tree: &FileTree, id: NodeId) -> Vec<String> {
        tree.node(id)
            .children
            .as_ref()
            .unwrap()
            .iter()
            .map(|c| tree.node(*c).name.clone())
            .collect()
    }

    #[test]
    fn lists_root_lazily_sorted_and_excluding_build_dirs() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        fs::create_dir_all(root.join("src/deep")).unwrap();
        fs::create_dir_all(root.join("node_modules/pkg")).unwrap();
        fs::create_dir_all(root.join("target/debug")).unwrap();
        fs::write(root.join("b.txt"), "b").unwrap();
        fs::write(root.join("A.rs"), "a").unwrap();
        fs::write(root.join("src/deep/x.rs"), "x").unwrap();

        let ws = Workspace::open(root, |_| TrustState::Restricted, &["target".into()]).unwrap();
        assert_eq!(names(&ws.tree, ws.tree.root()), ["src", "A.rs", "b.txt"]);
        // Only the root is loaded: 1 root + 3 children.
        assert_eq!(ws.tree.loaded_nodes(), 4);
        assert_eq!(ws.trust(), TrustState::Restricted);
    }

    #[test]
    fn version_moves_with_every_listing_and_reset() {
        let dir = tempfile::tempdir().unwrap();
        fs::create_dir(dir.path().join("empty")).unwrap();
        let mut ws = Workspace::open(dir.path(), |_| TrustState::Trusted, &[]).unwrap();
        let start = ws.tree.version();
        let empty = ws.tree.node(ws.tree.root()).children.as_ref().unwrap()[0];
        // Even an empty folder's listing is a change (no nodes are added).
        let job = ws.tree.begin_expand(empty).unwrap();
        assert!(ws.tree.finish_expand(&job, job.run()));
        assert_eq!(ws.tree.version(), start + 1);
        ws.tree.reset();
        assert_eq!(ws.tree.version(), start + 2);
    }

    #[test]
    fn expands_on_demand_and_rejects_files() {
        let dir = tempfile::tempdir().unwrap();
        fs::create_dir(dir.path().join("src")).unwrap();
        fs::write(dir.path().join("src/main.rs"), "").unwrap();
        let mut ws = Workspace::open(dir.path(), |_| TrustState::Trusted, &[]).unwrap();
        let src = ws.tree.node(ws.tree.root()).children.as_ref().unwrap()[0];
        assert!(ws.tree.node(src).children.is_none());
        ws.tree.expand(src).unwrap();
        assert_eq!(names(&ws.tree, src), ["main.rs"]);
        fs::write(dir.path().join("new.txt"), "").unwrap();
        ws.tree.reload().unwrap();
        assert_eq!(
            ws.tree.loaded_nodes(),
            3,
            "reload keeps only the root listing"
        );
        assert!(ws.tree.find(&ws.root().join("new.txt")).is_some());
        assert!(matches!(
            Workspace::open(
                &dir.path().join("src/main.rs"),
                |_| TrustState::Trusted,
                &[]
            ),
            Err(WorkspaceError::NotADirectory { .. })
        ));
        assert!(
            Workspace::open(&dir.path().join("missing"), |_| TrustState::Trusted, &[]).is_err()
        );
    }

    #[cfg(unix)]
    #[test]
    fn symlink_cycles_are_not_followed() {
        let dir = tempfile::tempdir().unwrap();
        fs::create_dir(dir.path().join("a")).unwrap();
        std::os::unix::fs::symlink(dir.path(), dir.path().join("a/loop")).unwrap();
        let mut ws = Workspace::open(dir.path(), |_| TrustState::Trusted, &[]).unwrap();
        let a = ws.tree.node(ws.tree.root()).children.as_ref().unwrap()[0];
        ws.tree.expand(a).unwrap();
        let link = ws.tree.node(a).children.as_ref().unwrap()[0];
        assert!(ws.tree.node(link).is_symlink);
        let err = ws.tree.expand(link).unwrap_err();
        assert!(err.contains("loops back"), "{err}");
    }

    #[cfg(unix)]
    #[test]
    fn unreadable_directories_report_errors() {
        use std::os::unix::fs::PermissionsExt;
        let dir = tempfile::tempdir().unwrap();
        let locked = dir.path().join("locked");
        fs::create_dir(&locked).unwrap();
        fs::set_permissions(&locked, fs::Permissions::from_mode(0o000)).unwrap();
        let readable_anyway = fs::read_dir(&locked).is_ok(); // e.g. running as root
        let mut ws = Workspace::open(dir.path(), |_| TrustState::Trusted, &[]).unwrap();
        let node = ws.tree.node(ws.tree.root()).children.as_ref().unwrap()[0];
        let result = ws.tree.expand(node);
        fs::set_permissions(&locked, fs::Permissions::from_mode(0o755)).unwrap();
        if !readable_anyway {
            assert_eq!(result.unwrap_err(), "permission denied");
        }
    }
}
