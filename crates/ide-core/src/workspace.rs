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
}

#[derive(Debug)]
pub struct FileTree {
    nodes: Vec<FileNode>,
    excluded: BTreeSet<String>,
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
}

/// Result of [`ExpandJob::run`].
pub type Listing = Result<(Vec<FileNode>, usize), String>;

impl ExpandJob {
    pub fn run(&self) -> Listing {
        list_directory(&self.path, self.depth, &self.excluded)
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
            }],
            excluded,
            epoch: 0,
            version: 0,
        }
    }

    /// Folder names hidden in the explorer (and skipped by search).
    pub fn excluded(&self) -> &BTreeSet<String> {
        &self.excluded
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
        let result = list_directory(&node.path, node.depth + 1, &self.excluded);
        self.store_listing(id, result)
    }

    /// Mark a directory as loading and describe the read, unless it is
    /// already loaded or loading.
    pub fn begin_expand(&mut self, id: NodeId) -> Option<ExpandJob> {
        let node = self.nodes.get_mut(id.0)?;
        if node.kind != NodeKind::Directory || node.children.is_some() || node.loading {
            return None;
        }
        node.loading = true;
        Some(ExpandJob {
            node: id,
            epoch: self.epoch,
            path: node.path.clone(),
            depth: node.depth + 1,
            excluded: self.excluded.clone(),
        })
    }

    /// Store a listing produced by [`ExpandJob::run`]. Returns `false` if
    /// the tree was reloaded since the job started (the listing is dropped).
    pub fn finish_expand(&mut self, job: &ExpandJob, listing: Listing) -> bool {
        if job.epoch != self.epoch || job.node.0 >= self.nodes.len() {
            return false;
        }
        self.nodes[job.node.0].loading = false;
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

    /// Find a loaded node by path.
    pub fn find(&self, path: &Path) -> Option<NodeId> {
        self.nodes.iter().position(|n| n.path == path).map(NodeId)
    }
}

/// Read one directory: entries sorted (directories first), excluded names
/// skipped, at most [`MAX_ENTRIES_PER_DIR`] returned plus the count omitted.
fn list_directory(dir: &Path, depth: usize, excluded: &BTreeSet<String>) -> Listing {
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
        children.push(FileNode {
            path: entry.path(),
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

/// An opened folder. Identity is the canonical root path; UI state such as
/// the selected tree node lives in the UI.
#[derive(Debug)]
pub struct Workspace {
    root: PathBuf,
    trust: TrustState,
    pub tree: FileTree,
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
        Ok(Self {
            trust: trust(&root),
            root,
            tree,
        })
    }

    pub fn root(&self) -> &Path {
        &self.root
    }

    pub fn name(&self) -> &str {
        &self.tree.node(self.tree.root()).name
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

#[cfg(test)]
mod tests {
    use super::*;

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
