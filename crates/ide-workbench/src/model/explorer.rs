//! The Explorer: the core's file trees, read one folder at a time when it
//! is expanded. A port of the WebView workbench's `Explorer.tsx`
//! (`visibleRows`, `parentOf`, its keys) over the core's own trees instead
//! of a wire reply.
//!
//! Expansion and focus are kept here by [`Key`] (a folder of the workspace
//! and a relative path), so they survive a reload of the tree. The rows of
//! the expanded tree are flattened once per change of the trees or the
//! expansion and kept as small entries; a host asks for the full [`Row`]
//! of the rows it draws only, so a million listed entries cost one flat
//! vector and the drawn rows. A folder that is expanded but not read is
//! returned by [`Explorer::refresh`] for the host to ask the core for.
//!
//! With one folder open its entries are the top level; with several, each
//! folder is a top-level row named by its label (as in the WebView).
//!
//! The project tool window shows the same tree in three [`View`]s (UI-007):
//! the focused project view (the projects the project providers found,
//! their targets and references, then their files), All Files (the tree
//! above) and Open Files (the open documents from the tab model, grouped by
//! project or folder). Rows that are not files carry a logical [`Key`]
//! (one whose path starts with `/`, which no relative path does), so focus,
//! expansion and keys work the same in every view.

use std::collections::{BTreeMap, HashSet};
use std::path::PathBuf;

use ide_core::documents::DocumentId;
use ide_core::languages::provider::{ProjectDescriptor, TargetKind};
use ide_core::trust::Permission;
use ide_core::workspace::{NodeId, NodeKind, RootId};
use ide_core::{Ide, ProjectsState};

use super::file_icons::{self, FileIcon};
use super::roots::{RootRow, root_badge};
use super::tabs::Groups;

/// A place in the Explorer: a workspace folder and a `/`-separated path
/// inside it (empty for the folder itself).
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Key {
    pub root: RootId,
    pub rel: String,
}

impl Key {
    pub fn new(root: RootId, rel: impl Into<String>) -> Self {
        Self {
            root,
            rel: rel.into(),
        }
    }

    /// The parent in the tree (`None` for a folder of the workspace).
    pub fn parent(&self) -> Option<Key> {
        if self.rel.is_empty() {
            return None;
        }
        Some(Key::new(self.root, parent_of(&self.rel)))
    }

    fn child(&self, name: &str) -> Key {
        if self.rel.is_empty() {
            Key::new(self.root, name)
        } else {
            Key::new(self.root, format!("{}/{name}", self.rel))
        }
    }

    /// A row that is not a file or folder (a project, a target, a group of
    /// open files): its path starts with `/`, which no relative path does.
    pub fn is_logical(&self) -> bool {
        self.rel.starts_with('/')
    }

    /// Whether `self` is `other` or inside it.
    pub fn within(&self, other: &Key) -> bool {
        self.root == other.root
            && (other.rel.is_empty()
                || self.rel == other.rel
                || self
                    .rel
                    .strip_prefix(&other.rel)
                    .is_some_and(|r| r.starts_with('/')))
    }
}

/// Parent folder of a relative path (`""` for a top-level entry).
pub fn parent_of(path: &str) -> &str {
    path.rfind('/').map_or("", |i| &path[..i])
}

/// A version-control mark beside a row.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Badge {
    /// One letter (`M`, `A`, `U`, …), or `•` for a folder that contains
    /// changes.
    pub mark: &'static str,
    /// What the mark means, for the tooltip and assistive technology.
    pub title: String,
    pub change: &'static str,
    pub inherited: bool,
}

/// The letter and words for a provider-neutral change (`vcs.ts`
/// `changeMark`).
pub fn change_mark(change: &str) -> (&'static str, &'static str) {
    match change {
        "modified" => ("M", "Modified"),
        "added" => ("A", "Added"),
        "deleted" => ("D", "Deleted"),
        "renamed" => ("R", "Renamed"),
        "copied" => ("C", "Copied"),
        "typechanged" => ("T", "Type changed"),
        "untracked" => ("U", "Untracked"),
        "ignored" => ("I", "Ignored"),
        "conflicted" => ("!", "Conflicted"),
        _ => ("?", "Changed"),
    }
}

/// The tooltip of a badge (`vcs.ts` `badgeTitle`).
pub fn badge_title(change: &str, inherited: bool, states: &[String]) -> String {
    let (_, words) = change_mark(change);
    if inherited {
        return format!("Contains {} files", words.to_lowercase());
    }
    if states.is_empty() {
        words.to_string()
    } else {
        format!("{words} ({})", states.join(", "))
    }
}

/// What a host draws for one row.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Row {
    pub key: Key,
    pub name: String,
    /// 0 for the top level.
    pub depth: usize,
    pub folder: bool,
    pub expanded: bool,
    pub symlink: bool,
    pub ignored: bool,
    /// Being read.
    pub loading: bool,
    /// Why the folder could not be read.
    pub error: Option<String>,
    /// Entries of the folder past the core's listing bound.
    pub omitted: usize,
    pub vcs: Option<Badge>,
    /// A workspace folder's own state ("restricted, sharing off").
    pub root_badge: String,
    /// The file of the active editor.
    pub active: bool,
    /// An open document with unsaved changes.
    pub dirty: bool,
    pub focused: bool,
    /// What the row stands for.
    pub kind: Kind,
    /// Words shown after the name (a project's language and provider, a
    /// target's kind, an open file's folder).
    pub detail: String,
    /// The folder or file a logical row stands for (a project's folder).
    pub place: Option<Key>,
    /// An open document (Open Files).
    pub doc: Option<DocumentId>,
    /// Pinned in an editor group (Open Files).
    pub pinned: bool,
    /// The file-type or folder icon of a file, folder or open document
    /// (none for workspace folders and logical rows, which have their
    /// kind's icon).
    pub icon: Option<FileIcon>,
}

/// What a row stands for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    /// A file or folder of the workspace.
    File,
    /// A workspace folder (focused and open-files views, several folders).
    Root,
    /// A project a project provider found.
    Project,
    /// A group of rows: a project's targets, open files of one project.
    Group,
    /// A target of a project (package, library, binary, test, example).
    Target,
    /// A target another one references.
    Reference,
    /// A fact the provider could not read without building.
    Fact,
    /// Words about the view itself ("No project provider describes…").
    Note,
    /// An open document.
    Document,
}

impl Row {
    /// The name assistive technology reads: the name and its states.
    pub fn accessible_name(&self) -> String {
        let mut name = self.name.clone();
        if !self.detail.is_empty() {
            name.push_str(&format!(", {}", self.detail));
        }
        if self.pinned {
            name.push_str(", pinned");
        }
        if self.symlink {
            name.push_str(", link");
        }
        if self.ignored {
            name.push_str(", ignored");
        }
        if !self.root_badge.is_empty() {
            name.push_str(&format!(", {}", self.root_badge));
        }
        if let Some(b) = &self.vcs {
            name.push_str(&format!(", {}", b.title));
        }
        if self.dirty {
            name.push_str(", modified");
        }
        if self.loading {
            name.push_str(", loading");
        }
        name
    }

    /// The tooltip: the path, then its states (`Explorer.tsx` title).
    pub fn tooltip(&self, label: Option<&str>) -> String {
        if self.kind != Kind::File {
            let place = self.place.as_ref().map_or(String::new(), |p| match label {
                Some(l) if p.rel.is_empty() => format!(" ({l})"),
                Some(l) => format!(" ({l}/{})", p.rel),
                None if p.rel.is_empty() => String::new(),
                None => format!(" ({})", p.rel),
            });
            return if self.detail.is_empty() {
                format!("{}{place}", self.name)
            } else {
                format!("{}, {}{place}", self.name, self.detail)
            };
        }
        let mut text = match label {
            Some(l) if self.key.rel.is_empty() => l.to_string(),
            Some(l) => format!("{l}/{}", self.key.rel),
            None => self.key.rel.clone(),
        };
        if self.symlink {
            text.push_str(" (link)");
        }
        if self.ignored {
            text.push_str(" (ignored)");
        }
        if let Some(b) = &self.vcs {
            text.push_str(&format!(" ({})", b.title));
        }
        text
    }
}

/// A key the tree handles (`Explorer.tsx` `onKey`, plus Home, End and
/// pages, which a tree in a screen reader's model has).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Nav {
    Up,
    Down,
    /// Expand a folder, or move to its first entry when it is open.
    Right,
    /// Collapse a folder, or move to the parent.
    Left,
    Home,
    End,
    PageUp(usize),
    PageDown(usize),
    /// Open a file, or expand or collapse a folder.
    Enter,
    /// The context menu of the focused row.
    Menu,
}

/// What a host does after a key.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Run {
    Nothing,
    /// Focus moved (scroll the row into view).
    Moved,
    Open(Key),
    Menu(Key),
}

/// A shown row: a node of a folder's tree, or a logical item.
#[derive(Debug, Clone, Copy)]
enum Flat {
    File {
        root: usize,
        node: NodeId,
        depth: u16,
    },
    Item {
        index: u32,
        depth: u16,
    },
}

impl Flat {
    fn depth(self) -> u16 {
        match self {
            Flat::File { depth, .. } | Flat::Item { depth, .. } => depth,
        }
    }
}

/// A logical row of the focused or open-files view.
#[derive(Debug, Clone)]
struct Item {
    key: Key,
    name: String,
    detail: String,
    kind: Kind,
    expandable: bool,
    place: Option<Key>,
    doc: Option<DocumentId>,
    pinned: bool,
    /// The kind of a target row (its icon).
    target: Option<TargetKind>,
    /// The frameworks of a project row (its icon).
    frameworks: Vec<String>,
}

/// An open document: its id, path and whether a group pins it.
type OpenDoc = (DocumentId, PathBuf, bool);

/// A group of the open-files view: id, root for its key, title, detail,
/// documents.
type OpenGroup = (String, RootId, String, String, Vec<OpenDoc>);

/// The three views of the project tool window.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum View {
    /// The projects the providers found, then their files.
    #[default]
    Project,
    /// Every file of every workspace folder.
    Files,
    /// The open documents.
    Open,
}

impl View {
    pub const ALL: [View; 3] = [View::Project, View::Files, View::Open];

    /// The stored value.
    pub fn id(self) -> &'static str {
        match self {
            View::Project => "project",
            View::Files => "files",
            View::Open => "open",
        }
    }

    pub fn from_id(id: &str) -> Option<View> {
        View::ALL.into_iter().find(|v| v.id() == id)
    }

    pub fn title(self) -> &'static str {
        match self {
            View::Project => "Project",
            View::Files => "All Files",
            View::Open => "Open Files",
        }
    }
}

/// Layout option keys (`WorkbenchLayout::options`, per workspace).
pub const VIEW_OPTION: &str = "explorer.view";
pub const FOLLOW_OPTION: &str = "explorer.follow";

/// The words of a target kind.
pub fn target_kind(kind: TargetKind) -> &'static str {
    match kind {
        TargetKind::Package => "package",
        TargetKind::Solution => "solution",
        TargetKind::Library => "library",
        TargetKind::Binary => "binary",
        TargetKind::Test => "test",
        TargetKind::Example => "example",
    }
}

/// A project id in a logical key: `/` and `%` escaped.
fn escape(id: &str) -> String {
    id.replace('%', "%25").replace('/', "%2F")
}

/// Logical rows that start open (a workspace folder, a project, a group of
/// open files); others start closed.
fn starts_open(key: &Key) -> bool {
    let rel = key.rel.as_str();
    rel == "/r"
        || rel.strip_prefix("/p/").is_some_and(|r| !r.contains('/'))
        || rel.strip_prefix("/o/").is_some_and(|r| !r.contains('/'))
}

/// The node of folder `rel` in a tree: `Err(Some(node))` when a folder on
/// the way is not read yet (read it), `Err(None)` when it is not there.
fn find_dir(tree: &ide_core::workspace::FileTree, rel: &str) -> Result<NodeId, Option<NodeId>> {
    let mut at = tree.root();
    for part in rel.split('/').filter(|p| !p.is_empty()) {
        let node = tree.node(at);
        let Some(children) = &node.children else {
            return Err((!node.loading).then_some(at));
        };
        match children.iter().find(|c| tree.node(**c).name == part) {
            Some(c) => at = *c,
            None => return Err(None),
        }
    }
    Ok(at)
}

/// The Explorer's own state: what is expanded and focused, and the
/// flattened rows.
#[derive(Debug, Default)]
pub struct Explorer {
    expanded: HashSet<Key>,
    /// Logical rows that start open and were closed.
    collapsed: HashSet<Key>,
    focus: Option<Key>,
    /// Index of the focused row when last found (a hint, checked).
    focus_hint: usize,
    flat: Vec<Flat>,
    items: Vec<Item>,
    stamp: Option<Vec<u64>>,
    /// What the focused or open-files rows were built from.
    sources: Option<(u64, Vec<OpenDoc>)>,
    /// The projects' fingerprint, read again only after the core marked
    /// them changed ([`Explorer::projects_changed`]): a frame does not
    /// scan the discovery report.
    projects: Option<u64>,
    /// Fingerprints computed (the scan the invalidation gate saves).
    pub project_scans: u64,
    expansion: u64,
    /// Folders that have a project's row, while the focused view is made:
    /// what is in them is listed there and nowhere else. A key twice in
    /// the rows would be one row for the keyboard and a screen reader.
    owned: HashSet<Key>,
    view: View,
    /// Follow Active File: the tree selects the active editor's file.
    pub follow: bool,
    /// The document last followed.
    followed: Option<DocumentId>,
    /// Times the rows were flattened since start (a hidden Explorer
    /// flattens nothing).
    pub flattens: u64,
    /// Focus moved by a key or [`Explorer::reveal`]: the host scrolls the
    /// focused row into view, gives it keyboard focus and clears this.
    pub focus_requested: bool,
    /// The focused row moved without the person asking (Follow Active
    /// File): the host scrolls it into view, leaves keyboard focus where
    /// it is and clears this.
    pub scroll_requested: bool,
}

impl Explorer {
    /// An Explorer showing `view`, following the active file.
    pub fn new(view: View) -> Self {
        Self {
            view,
            follow: true,
            ..Self::default()
        }
    }

    /// The view shown.
    pub fn view(&self) -> View {
        self.view
    }

    /// Show another view. Expansion is kept: a folder open in one view is
    /// open in the others.
    pub fn set_view(&mut self, view: View) {
        if self.view != view {
            self.view = view;
            self.expansion += 1;
            self.focus_requested = false;
            self.scroll_requested = self.focus.is_some();
        }
    }

    /// Read the view and Follow Active File from a workspace's layout
    /// options (unknown or missing values give the defaults: the focused
    /// view, following on).
    pub fn load_options(&mut self, options: &BTreeMap<String, String>) {
        self.set_view(
            options
                .get(VIEW_OPTION)
                .and_then(|v| View::from_id(v))
                .unwrap_or_default(),
        );
        self.follow = options.get(FOLLOW_OPTION).is_none_or(|v| v != "false");
    }

    /// Write the view and Follow Active File into layout options.
    pub fn save_options(&self, options: &mut BTreeMap<String, String>) {
        options.insert(VIEW_OPTION.into(), self.view.id().into());
        options.insert(FOLLOW_OPTION.into(), self.follow.to_string());
    }

    /// Whether a folder or logical row is expanded.
    pub fn is_expanded(&self, key: &Key) -> bool {
        if starts_open(key) {
            !self.collapsed.contains(key)
        } else {
            self.expanded.contains(key)
        }
    }

    /// Expand or collapse a folder (`open` None toggles). Collapsing a
    /// folder collapses everything inside it.
    pub fn toggle(&mut self, key: &Key, open: Option<bool>) {
        let is_open = self.is_expanded(key);
        let want = open.unwrap_or(!is_open);
        if want == is_open {
            return;
        }
        if starts_open(key) {
            if want {
                self.collapsed.remove(key);
            } else {
                self.collapsed.insert(key.clone());
                self.expanded.retain(|k| !k.within(key));
            }
        } else if want {
            self.expanded.insert(key.clone());
        } else {
            self.expanded.retain(|k| !k.within(key));
        }
        self.expansion += 1;
    }

    /// Collapse everything: folders, targets, projects and groups of open
    /// files. Workspace folders of the focused view stay open, so the
    /// projects stay in sight.
    pub fn collapse_all(&mut self) {
        self.expanded.clear();
        for item in &self.items {
            if starts_open(&item.key) && item.kind != Kind::Root {
                self.collapsed.insert(item.key.clone());
            }
        }
        self.expansion += 1;
        if self
            .focus
            .as_ref()
            .is_some_and(|f| self.index_of_key(f).is_none())
        {
            self.focus = None;
        }
    }

    /// Forget expansion and focus of a folder of the workspace that went
    /// away, and of entries that no longer exist.
    pub fn retain_roots(&mut self, ide: &Ide) {
        let before = self.expanded.len() + self.collapsed.len();
        let live = |k: &Key| ide.roots().iter().any(|r| r.id() == k.root);
        self.expanded.retain(live);
        self.collapsed.retain(live);
        if self.expanded.len() + self.collapsed.len() != before {
            self.expansion += 1;
        }
        if self
            .focus
            .as_ref()
            .is_some_and(|f| !f.is_logical() && !live(f))
        {
            self.focus = None;
        }
    }

    /// Bring the rows up to date with the core's trees. Returns the
    /// folders that are expanded but not read yet, for the host to ask the
    /// core to read (`Ide::expand_root_directory`). The open-files view
    /// reads no tab model here: use [`Explorer::refresh_with`].
    pub fn refresh(&mut self, ide: &Ide) -> Vec<(RootId, NodeId)> {
        self.refresh_with(ide, &Groups::default())
    }

    /// The core marked the projects changed (it marks `Tasks` whenever
    /// discovery starts, finishes or is forgotten; a resync too): the
    /// focused and open-files views read them again on the next refresh.
    pub fn projects_changed(&mut self) {
        self.projects = None;
    }

    fn projects_fingerprint(&mut self, ide: &Ide) -> u64 {
        *self.projects.get_or_insert_with(|| {
            self.project_scans += 1;
            projects_fingerprint(ide)
        })
    }

    /// [`Explorer::refresh`] with the editor groups the open-files view
    /// lists.
    pub fn refresh_with(
        &mut self,
        ide: &Ide,
        tabs: &Groups<super::shell::TabKey>,
    ) -> Vec<(RootId, NodeId)> {
        let mut stamp = vec![ide.roots_generation(), self.expansion];
        stamp.extend(ide.roots().iter().map(|r| r.tree.version()));
        let sources = match self.view {
            View::Files => None,
            View::Project => Some((self.projects_fingerprint(ide), Vec::new())),
            View::Open => Some((self.projects_fingerprint(ide), open_documents(ide, tabs))),
        };
        if self.stamp.as_ref() == Some(&stamp) && self.sources == sources {
            return Vec::new();
        }
        self.stamp = Some(stamp);
        self.sources = sources;
        self.flattens += 1;
        self.flat.clear();
        self.items.clear();
        let mut load = Vec::new();
        match self.view {
            View::Files => self.flatten_files(ide, &mut load),
            View::Project => self.flatten_projects(ide, &mut load),
            View::Open => self.flatten_open(ide),
        }
        load
    }

    fn flatten_files(&mut self, ide: &Ide, load: &mut Vec<(RootId, NodeId)>) {
        let multi = ide.roots().len() > 1;
        for index in 0..ide.roots().len() {
            let root = &ide.roots()[index];
            let top = Key::new(root.id(), "");
            if multi {
                self.flat.push(Flat::File {
                    root: index,
                    node: root.tree.root(),
                    depth: 0,
                });
                if !self.expanded.contains(&top) {
                    continue;
                }
            }
            self.walk(ide, index, root.tree.root(), top, u16::from(multi), load);
        }
    }

    /// Push the entries of folder `dir` (key `key`) at `depth`, and of
    /// every expanded folder inside it.
    fn walk(
        &mut self,
        ide: &Ide,
        index: usize,
        dir: NodeId,
        key: Key,
        depth: u16,
        load: &mut Vec<(RootId, NodeId)>,
    ) {
        let root = &ide.roots()[index];
        let tree = &root.tree;
        let mut pending: Vec<(NodeId, u16, Key)> = Vec::new();
        let node = tree.node(dir);
        match &node.children {
            None if !node.loading => load.push((root.id(), dir)),
            None => {}
            Some(children) => {
                pending.extend(children.iter().rev().map(|c| (*c, depth, key.clone())))
            }
        }
        while let Some((id, depth, parent)) = pending.pop() {
            let node = tree.node(id);
            if !self.owned.is_empty() && self.owned.contains(&parent.child(&node.name)) {
                continue;
            }
            self.flat.push(Flat::File {
                root: index,
                node: id,
                depth,
            });
            if node.kind != NodeKind::Directory {
                continue;
            }
            let key = parent.child(&node.name);
            if !self.expanded.contains(&key) {
                continue;
            }
            match &node.children {
                None if !node.loading => load.push((root.id(), id)),
                None => {}
                Some(children) => pending.extend(
                    children
                        .iter()
                        .rev()
                        .map(|c| (*c, depth.saturating_add(1), key.clone())),
                ),
            }
        }
    }

    fn push_item(&mut self, item: Item, depth: u16) -> bool {
        let open = item.expandable && self.is_expanded(&item.key);
        self.items.push(item);
        self.flat.push(Flat::Item {
            index: (self.items.len() - 1) as u32,
            depth,
        });
        open
    }

    fn note(&mut self, root: RootId, name: &str, depth: u16) {
        self.push_item(
            Item {
                key: Key::new(root, format!("/n/{}", self.items.len())),
                name: name.into(),
                detail: String::new(),
                kind: Kind::Note,
                expandable: false,
                place: None,
                doc: None,
                pinned: false,
                target: None,
                frameworks: Vec::new(),
            },
            depth,
        );
    }

    /// The focused view: per workspace folder, the projects the providers
    /// found there (targets, references, then the project's files); a
    /// folder no provider describes says so and shows its files.
    fn flatten_projects(&mut self, ide: &Ide, load: &mut Vec<(RootId, NodeId)>) {
        let multi = ide.roots().len() > 1;
        // The logical project model (P4-007) replaces the raw discovery
        // report as this view's source; the previous model stays shown
        // while discovery re-runs after a manifest change.
        let model = ide.project_model();
        let (projects, status): (Vec<&ProjectDescriptor>, Option<String>) = match ide.projects() {
            ProjectsState::Ready(_) => (
                model.projects.iter().map(|p| &p.descriptor).collect(),
                model.truncated.then(|| {
                    "Some projects may be missing: the workspace is too large to read in full."
                        .to_string()
                }),
            ),
            ProjectsState::NotRequested | ProjectsState::Discovering
                if !model.projects.is_empty() =>
            {
                (
                    model.projects.iter().map(|p| &p.descriptor).collect(),
                    Some("Project files changed: updating…".into()),
                )
            }
            ProjectsState::NotRequested | ProjectsState::Discovering => {
                (Vec::new(), Some("Finding projects…".into()))
            }
            ProjectsState::Failed(why) => (
                Vec::new(),
                Some(format!("Projects could not be found: {why}")),
            ),
        };
        let ready = matches!(ide.projects(), ProjectsState::Ready(_)) || !model.projects.is_empty();
        for index in 0..ide.roots().len() {
            let root = &ide.roots()[index];
            let id = root.id();
            let top = Key::new(id, "");
            let base = u16::from(multi);
            if multi {
                let open = self.push_item(
                    Item {
                        key: Key::new(id, "/r"),
                        name: root.label().to_string(),
                        detail: String::new(),
                        kind: Kind::Root,
                        expandable: true,
                        place: Some(top.clone()),
                        doc: None,
                        pinned: false,
                        target: None,
                        frameworks: Vec::new(),
                    },
                    0,
                );
                if !open {
                    continue;
                }
            }
            if let Some(status) = &status {
                self.note(id, status, base);
            }
            let mut mine: Vec<(Key, &ProjectDescriptor)> = projects
                .iter()
                .filter_map(|p| {
                    let path = if p.root.is_absolute() {
                        p.root.clone()
                    } else {
                        root.root().join(&p.root)
                    };
                    Key::from_local(ide, &path)
                        .filter(|k| k.root == id)
                        .map(|k| (k, *p))
                })
                .collect();
            mine.sort_by(|a, b| a.0.rel.cmp(&b.0.rel).then(a.1.id.cmp(&b.1.id)));
            if mine.is_empty() {
                if ready {
                    self.note(
                        id,
                        "No project provider describes this folder. Showing its files.",
                        base,
                    );
                }
                self.walk(ide, index, root.tree.root(), top, base, load);
                continue;
            }
            let covered = mine.iter().any(|(k, _)| k.rel.is_empty());
            self.owned = mine.iter().map(|(dir, _)| dir.clone()).collect();
            let mut listed: Option<(Key, &str)> = None;
            for (dir, project) in mine {
                // Projects of one folder follow each other: the first has
                // the files.
                let with = listed.take().filter(|(of, _)| *of == dir).map(|w| w.1);
                self.project(ide, dir.clone(), project, with, base, load);
                listed = Some((dir, with.unwrap_or(project.language.as_str())));
            }
            if !covered {
                // Files outside every project: the folder itself, closed
                // until asked for.
                self.flat.push(Flat::File {
                    root: index,
                    node: root.tree.root(),
                    depth: base,
                });
                if self.expanded.contains(&top) {
                    self.walk(ide, index, root.tree.root(), top, base + 1, load);
                }
            }
            self.owned.clear();
        }
    }

    fn project(
        &mut self,
        ide: &Ide,
        dir: Key,
        p: &ProjectDescriptor,
        files_with: Option<&str>,
        depth: u16,
        load: &mut Vec<(RootId, NodeId)>,
    ) {
        let Some(index) = ide.roots().iter().position(|r| r.id() == dir.root) else {
            return;
        };
        let root = &ide.roots()[index];
        let id = root.id();
        let base = format!("/p/{}", escape(&p.id));
        let name = if dir.rel.is_empty() {
            root.label().to_string()
        } else {
            dir.rel.rsplit('/').next().unwrap_or(&dir.rel).to_string()
        };
        let model = ide.project_model();
        let entry = model.index_of(&p.id).map(|i| (i, &model.projects[i]));
        let mut detail = p.language.as_str().to_owned();
        let frameworks = ide.project_frameworks(&p.id);
        for f in frameworks {
            detail.push_str(&format!(" · {}", f.name));
            if let Some(v) = &f.version {
                detail.push_str(&format!(" {v}"));
            }
        }
        detail.push_str(&format!(" · {}", p.provider));
        if let Some(g) = entry.and_then(|(_, e)| e.group) {
            detail.push_str(&format!(" · in {}", model.groups[g].name));
        }
        use ide_core::project_model::EvaluationStatus;
        match ide.project_evaluation(&p.id) {
            EvaluationStatus::Running { .. } => detail.push_str(" · evaluating…"),
            EvaluationStatus::Stale { .. } => detail.push_str(" · evaluation out of date"),
            EvaluationStatus::Failed(_) => detail.push_str(" · evaluation failed"),
            EvaluationStatus::Ready { .. } | EvaluationStatus::None => {
                if p.model.origin.is_evaluated() {
                    detail.push_str(" · evaluated");
                }
            }
        }
        let open = self.push_item(
            Item {
                key: Key::new(id, base.clone()),
                name,
                detail,
                kind: Kind::Project,
                expandable: true,
                place: Some(dir.clone()),
                doc: None,
                pinned: false,
                target: None,
                frameworks: frameworks.iter().map(|f| f.id.clone()).collect(),
            },
            depth,
        );
        if !open {
            return;
        }
        if !p.targets.is_empty() {
            let open = self.push_item(
                Item {
                    key: Key::new(id, format!("{base}/t")),
                    name: "Targets".into(),
                    detail: p.targets.len().to_string(),
                    kind: Kind::Group,
                    expandable: true,
                    place: Some(dir.clone()),
                    doc: None,
                    pinned: false,
                    target: None,
                    frameworks: Vec::new(),
                },
                depth + 1,
            );
            if open {
                for (i, t) in p.targets.iter().enumerate() {
                    let key = Key::new(id, format!("{base}/t/{i}"));
                    let mut detail = target_kind(t.kind).to_string();
                    if let Some(package) = &t.package {
                        detail.push_str(&format!(" in {package}"));
                    }
                    if !t.frameworks.is_empty() {
                        detail.push_str(&format!(", {}", t.frameworks.join(", ")));
                    }
                    let open = self.push_item(
                        Item {
                            key: key.clone(),
                            name: t.name.clone(),
                            detail,
                            kind: Kind::Target,
                            expandable: !t.references.is_empty() || !t.unresolved.is_empty(),
                            place: Some(dir.clone()),
                            doc: None,
                            pinned: false,
                            target: Some(t.kind),
                            frameworks: Vec::new(),
                        },
                        depth + 2,
                    );
                    if !open {
                        continue;
                    }
                    for (j, r) in t.references.iter().enumerate() {
                        self.push_item(
                            Item {
                                key: Key::new(id, format!("{}/r/{j}", key.rel)),
                                name: r.clone(),
                                detail: "referenced".into(),
                                kind: Kind::Reference,
                                expandable: false,
                                place: None,
                                doc: None,
                                pinned: false,
                                target: None,
                                frameworks: Vec::new(),
                            },
                            depth + 3,
                        );
                    }
                    for (j, f) in t.unresolved.iter().enumerate() {
                        self.push_item(
                            Item {
                                key: Key::new(id, format!("{}/u/{j}", key.rel)),
                                name: f.clone(),
                                detail: "not known without building".into(),
                                kind: Kind::Fact,
                                expandable: false,
                                place: None,
                                doc: None,
                                pinned: false,
                                target: None,
                                frameworks: Vec::new(),
                            },
                            depth + 3,
                        );
                    }
                }
            }
        }
        // Source folders by role and project references, from the model.
        if let Some((at, entry)) = entry {
            let sets: Vec<_> = if entry.default_layout {
                Vec::new()
            } else {
                entry.source_sets.clone()
            };
            let refs: Vec<String> = model
                .edges
                .iter()
                .filter(|e| e.from == at)
                .map(|e| {
                    let other = &model.projects[e.to];
                    match e.kind {
                        ide_core::project_model::EdgeKind::SharedSource => {
                            format!("{} (shared sources)", other.name())
                        }
                        ide_core::project_model::EdgeKind::Reference(_) => other.name(),
                    }
                })
                .collect();
            for (tag, title, count) in [
                ("s", "Sources", sets.len()),
                ("d", "References", refs.len()),
            ] {
                if count == 0 {
                    continue;
                }
                let group = Key::new(id, format!("{base}/{tag}"));
                let open = self.push_item(
                    Item {
                        key: group.clone(),
                        name: title.into(),
                        detail: count.to_string(),
                        kind: Kind::Group,
                        expandable: true,
                        place: Some(dir.clone()),
                        doc: None,
                        pinned: false,
                        target: None,
                        frameworks: Vec::new(),
                    },
                    depth + 1,
                );
                if !open {
                    continue;
                }
                if tag == "s" {
                    for (j, set) in sets.iter().enumerate() {
                        let place = Key::from_local(ide, &set.path);
                        let name = place
                            .as_ref()
                            .map(|k| k.rel.clone())
                            .filter(|r| !r.is_empty())
                            .unwrap_or_else(|| set.path.display().to_string());
                        self.push_item(
                            Item {
                                key: Key::new(id, format!("{base}/s/{j}")),
                                name,
                                detail: set.kind.key().into(),
                                kind: Kind::Reference,
                                expandable: false,
                                place,
                                doc: None,
                                pinned: false,
                                target: None,
                                frameworks: Vec::new(),
                            },
                            depth + 2,
                        );
                    }
                } else {
                    for (j, name) in refs.iter().enumerate() {
                        self.push_item(
                            Item {
                                key: Key::new(id, format!("{base}/d/{j}")),
                                name: name.clone(),
                                detail: "project".into(),
                                kind: Kind::Reference,
                                expandable: false,
                                place: None,
                                doc: None,
                                pinned: false,
                                target: None,
                                frameworks: Vec::new(),
                            },
                            depth + 2,
                        );
                    }
                }
            }
        }
        if let Some(other) = files_with {
            let text = format!("The files of this folder are under {other} above.");
            self.note(id, &text, depth + 1);
            return;
        }
        match find_dir(&root.tree, &dir.rel) {
            Ok(node) => self.walk(ide, index, node, dir, depth + 1, load),
            Err(Some(node)) => load.push((id, node)),
            Err(None) => {}
        }
    }

    /// The open-files view: open documents in tab order, grouped by the
    /// project that contains them, else by workspace folder.
    fn flatten_open(&mut self, ide: &Ide) {
        let Some((_, docs)) = self.sources.clone() else {
            return;
        };
        let model = ide.project_model();
        let projects: Vec<(PathBuf, String, String)> = match ide.projects() {
            ProjectsState::Ready(_) => model
                .projects
                .iter()
                .map(|p| &p.descriptor)
                .map(|p| {
                    let path = match ide.roots().first() {
                        Some(r) if !p.root.is_absolute() => r.root().join(&p.root),
                        _ => p.root.clone(),
                    };
                    let name = path
                        .file_name()
                        .map_or_else(|| p.id.clone(), |n| n.to_string_lossy().into_owned());
                    (path, p.id.clone(), name)
                })
                .collect(),
            _ => Vec::new(),
        };
        let fallback = ide.roots().first().map_or(RootId(0), |r| r.id());
        // Group id -> (key root, title, detail, docs).
        let mut groups: Vec<OpenGroup> = Vec::new();
        for (doc, path, pinned) in docs {
            let untitled = ide.document(doc).is_none_or(|d| d.untitled);
            let place = (!untitled).then(|| Key::from_local(ide, &path)).flatten();
            let project = (!untitled)
                .then(|| {
                    projects
                        .iter()
                        .filter(|(dir, ..)| path.starts_with(dir))
                        .max_by_key(|(dir, ..)| dir.components().count())
                })
                .flatten();
            let (gid, root, title, detail) = match (project, &place) {
                (Some((_, id, name)), place) => (
                    format!("p:{id}"),
                    place.as_ref().map_or(fallback, |k| k.root),
                    name.clone(),
                    "project".to_string(),
                ),
                (None, Some(k)) => (
                    format!("r:{}", k.root.0),
                    k.root,
                    ide.roots()
                        .iter()
                        .find(|r| r.id() == k.root)
                        .map_or_else(String::new, |r| r.label().to_string()),
                    "folder".to_string(),
                ),
                (None, None) if untitled => {
                    ("u".into(), fallback, "Not saved".into(), String::new())
                }
                (None, None) if ide.is_scratch_path(&path) => {
                    ("s".into(), fallback, "Scratchpads".into(), String::new())
                }
                (None, None) => (
                    "o".into(),
                    fallback,
                    "Outside the workspace".into(),
                    String::new(),
                ),
            };
            match groups.iter_mut().find(|g| g.0 == gid) {
                Some(g) => g.4.push((doc, path, pinned)),
                None => groups.push((gid, root, title, detail, vec![(doc, path, pinned)])),
            }
        }
        for (gid, root, title, detail, docs) in groups {
            let open = self.push_item(
                Item {
                    key: Key::new(root, format!("/o/{}", escape(&gid))),
                    name: title,
                    detail,
                    kind: Kind::Group,
                    expandable: true,
                    place: None,
                    doc: None,
                    pinned: false,
                    target: None,
                    frameworks: Vec::new(),
                },
                0,
            );
            if !open {
                continue;
            }
            for (doc, path, pinned) in docs {
                let untitled = ide.document(doc).is_none_or(|d| d.untitled);
                let place = (!untitled).then(|| Key::from_local(ide, &path)).flatten();
                let name = ide
                    .document(doc)
                    .map_or_else(String::new, |d| d.file_name());
                let detail = match &place {
                    Some(k) => parent_of(&k.rel).to_string(),
                    None if untitled || ide.is_scratch_path(&path) => String::new(),
                    None => path
                        .parent()
                        .map_or_else(String::new, |p| p.display().to_string()),
                };
                self.push_item(
                    Item {
                        key: place
                            .clone()
                            .unwrap_or_else(|| Key::new(root, format!("/d/{doc:?}"))),
                        name,
                        detail,
                        kind: Kind::Document,
                        expandable: false,
                        place,
                        doc: Some(doc),
                        pinned,
                        target: None,
                        frameworks: Vec::new(),
                    },
                    1,
                );
            }
        }
    }

    /// Rows shown.
    pub fn len(&self) -> usize {
        self.flat.len()
    }

    pub fn is_empty(&self) -> bool {
        self.flat.is_empty()
    }

    /// The key of row `i`.
    pub fn key_of(&self, ide: &Ide, i: usize) -> Option<Key> {
        match *self.flat.get(i)? {
            Flat::Item { index, .. } => Some(self.items.get(index as usize)?.key.clone()),
            Flat::File { root, node, .. } => {
                let root = ide.roots().get(root)?;
                let node = root.tree.node(node);
                let rel = node.path.strip_prefix(root.root()).ok()?;
                let parts: Vec<&str> = rel
                    .components()
                    .map(|c| c.as_os_str().to_str())
                    .collect::<Option<_>>()?;
                Some(Key::new(root.id(), parts.join("/")))
            }
        }
    }

    /// The open document a row stands for (Open Files).
    pub fn document_of(&self, key: &Key) -> Option<DocumentId> {
        self.items
            .iter()
            .find(|i| &i.key == key)
            .and_then(|i| i.doc)
    }

    fn index_of_key(&self, key: &Key) -> Option<usize> {
        self.flat.iter().position(|f| match f {
            Flat::Item { index, .. } => self
                .items
                .get(*index as usize)
                .is_some_and(|i| &i.key == key),
            Flat::File { .. } => false,
        })
    }

    /// The row index of `key`, if shown.
    pub fn index_of(&self, ide: &Ide, key: &Key) -> Option<usize> {
        if self.key_of(ide, self.focus_hint).as_ref() == Some(key) {
            return Some(self.focus_hint);
        }
        if key.is_logical() || self.view == View::Open {
            return self.index_of_key(key);
        }
        // Compare nodes' paths in place, as bytes: building every row's
        // key costs a quarter of a second at a million rows, comparing
        // paths by component a third of that (`explorer_scale`).
        let index = ide.roots().iter().position(|r| r.id() == key.root)?;
        let tree = &ide.roots()[index].tree;
        let path = key.to_local(ide)?;
        self.flat.iter().position(|f| match f {
            Flat::File { root, node, .. } => {
                *root == index && tree.node(*node).path.as_os_str() == path.as_os_str()
            }
            Flat::Item { .. } => false,
        })
    }

    /// Everything a host draws for row `i`. `active` is the active editor's
    /// document.
    pub fn row(&self, ide: &Ide, i: usize, active: Option<DocumentId>) -> Option<Row> {
        let flat = *self.flat.get(i)?;
        let key = self.key_of(ide, i)?;
        let focused = self.focus.as_ref() == Some(&key);
        let (root, node, depth) = match flat {
            Flat::File { root, node, depth } => (root, node, depth),
            Flat::Item { index, depth } => {
                let item = self.items.get(index as usize)?;
                let doc = item.doc.and_then(|d| ide.document(d));
                return Some(Row {
                    name: doc.map_or_else(|| item.name.clone(), |d| d.file_name()),
                    depth: usize::from(depth),
                    folder: item.expandable,
                    expanded: item.expandable && self.is_expanded(&key),
                    symlink: false,
                    ignored: false,
                    loading: false,
                    error: None,
                    omitted: 0,
                    vcs: None,
                    root_badge: if item.kind == Kind::Root {
                        root_badge(&root_row(ide, key.root))
                    } else {
                        String::new()
                    },
                    active: item.doc.is_some() && item.doc == active,
                    dirty: doc.is_some_and(|d| d.is_dirty()),
                    focused,
                    kind: item.kind,
                    detail: item.detail.clone(),
                    place: item.place.clone(),
                    doc: item.doc,
                    pinned: item.pinned,
                    icon: match doc.filter(|_| item.kind == Kind::Document) {
                        Some(d) => Some(file_icons::of_file(ide, &d.path)),
                        None => {
                            file_icons::of_logical(ide, item.kind, item.target, &item.frameworks)
                        }
                    },
                    key,
                });
            }
        };
        let root = ide.roots().get(root)?;
        let node = root.tree.node(node);
        let is_root = key.rel.is_empty();
        let folder = node.kind == NodeKind::Directory;
        let open_doc = ide.editor_documents().find(|d| d.path == node.path);
        let vcs = if ide.vcs_active() {
            ide.vcs_path_status(&node.path).map(|s| {
                let change = s.change.id();
                let states: Vec<String> = s.states.iter().map(|st| st.label.clone()).collect();
                Badge {
                    mark: if s.inherited {
                        "•"
                    } else {
                        change_mark(change).0
                    },
                    title: badge_title(change, s.inherited, &states),
                    change,
                    inherited: s.inherited,
                }
            })
        } else {
            None
        };
        Some(Row {
            name: if is_root {
                root.label().to_string()
            } else {
                node.name.clone()
            },
            depth: usize::from(depth),
            folder,
            expanded: folder && self.expanded.contains(&key),
            symlink: node.is_symlink,
            ignored: node.ignored,
            loading: node.loading,
            error: node.error.clone(),
            omitted: node.omitted,
            vcs,
            root_badge: if is_root {
                root_badge(&root_row(ide, root.id()))
            } else {
                String::new()
            },
            active: open_doc.is_some_and(|d| Some(d.id) == active),
            dirty: open_doc.is_some_and(|d| d.is_dirty()),
            focused,
            kind: Kind::File,
            detail: String::new(),
            place: None,
            doc: None,
            pinned: false,
            icon: if is_root {
                None
            } else {
                Some(file_icons::of_path(
                    ide,
                    &node.path,
                    folder,
                    folder && self.expanded.contains(&key),
                ))
            },
            key,
        })
    }

    pub fn focus(&self) -> Option<&Key> {
        self.focus.as_ref()
    }

    /// Focus a row (a click focuses it too).
    pub fn set_focus(&mut self, ide: &Ide, key: Key) {
        if let Some(i) = self.index_of(ide, &key) {
            self.focus_hint = i;
        }
        self.focus = Some(key);
    }

    /// Focus row `i`, as shown now (a host that knows the row's index
    /// uses this: finding a row by its key reads every row).
    pub fn focus_row(&mut self, ide: &Ide, i: usize) {
        let _ = self.move_to(ide, i);
    }

    /// Index of the focused row (the first row when nothing is focused).
    pub fn focus_index(&self, ide: &Ide) -> Option<usize> {
        match &self.focus {
            Some(k) => self.index_of(ide, k),
            None => (!self.flat.is_empty()).then_some(0),
        }
    }

    fn move_to(&mut self, ide: &Ide, i: usize) -> Run {
        match self.key_of(ide, i) {
            Some(key) => {
                self.focus_hint = i;
                self.focus = Some(key);
                Run::Moved
            }
            None => Run::Nothing,
        }
    }

    /// Handle a key on the tree.
    pub fn nav(&mut self, ide: &Ide, nav: Nav) -> Run {
        let run = self.nav_inner(ide, nav);
        if run == Run::Moved {
            self.focus_requested = true;
        }
        run
    }

    fn nav_inner(&mut self, ide: &Ide, nav: Nav) -> Run {
        let Some(at) = self.focus_index(ide) else {
            return Run::Nothing;
        };
        let Some(key) = self.key_of(ide, at) else {
            return Run::Nothing;
        };
        let folder = match self.flat.get(at) {
            Some(Flat::File { root, node, .. }) => {
                ide.roots().get(*root).map(|r| r.tree.node(*node).kind) == Some(NodeKind::Directory)
            }
            Some(Flat::Item { index, .. }) => self
                .items
                .get(*index as usize)
                .is_some_and(|i| i.expandable),
            None => false,
        };
        let document = matches!(self.flat.get(at), Some(Flat::Item { index, .. })
            if self.items.get(*index as usize).is_some_and(|i| i.doc.is_some()));
        let last = self.flat.len().saturating_sub(1);
        match nav {
            Nav::Down => self.move_to(ide, (at + 1).min(last)),
            Nav::Up => self.move_to(ide, at.saturating_sub(1)),
            Nav::Home => self.move_to(ide, 0),
            Nav::End => self.move_to(ide, last),
            Nav::PageDown(n) => self.move_to(ide, (at + n.max(1)).min(last)),
            Nav::PageUp(n) => self.move_to(ide, at.saturating_sub(n.max(1))),
            Nav::Right if folder => {
                if self.is_expanded(&key) {
                    self.move_to(ide, (at + 1).min(last))
                } else {
                    self.toggle(&key, Some(true));
                    self.focus = Some(key);
                    Run::Moved
                }
            }
            Nav::Right => Run::Nothing,
            Nav::Left => {
                if folder && self.is_expanded(&key) {
                    self.toggle(&key, Some(false));
                    self.focus = Some(key);
                    Run::Moved
                } else if self.view != View::Files {
                    // The row above at a lower level.
                    let depth = self.flat[at].depth();
                    match (0..at).rev().find(|j| self.flat[*j].depth() < depth) {
                        Some(j) => self.move_to(ide, j),
                        None => Run::Nothing,
                    }
                } else if let Some(parent) = key
                    .parent()
                    .filter(|p| !p.rel.is_empty() || ide.roots().len() > 1)
                {
                    self.focus = Some(parent);
                    Run::Moved
                } else {
                    Run::Nothing
                }
            }
            Nav::Enter if folder => {
                self.toggle(&key, None);
                self.focus = Some(key);
                Run::Moved
            }
            Nav::Enter if document || !key.is_logical() => Run::Open(key),
            Nav::Enter => Run::Nothing,
            Nav::Menu => Run::Menu(key),
        }
    }

    /// Expand every folder above `key` so that it is shown, and focus it.
    pub fn reveal(&mut self, key: Key, multi_root: bool) {
        self.show_path(&key, multi_root);
        self.focus = Some(key);
        self.focus_requested = true;
    }

    /// Open what is above `key` in the view shown, and no more: in the
    /// focused view only the folders between the file's project and the
    /// file.
    fn show_path(&mut self, key: &Key, multi_root: bool) {
        if self.view == View::Open {
            return;
        }
        let floor = if self.view == View::Project {
            // The deepest project above the file, from the last rows built.
            let project = self
                .items
                .iter()
                .filter(|i| i.kind == Kind::Project)
                .filter_map(|i| i.place.clone().map(|p| (i.key.clone(), p)))
                .filter(|(_, p)| key.within(p) && key != p)
                // Of several in one folder, the first has the files.
                .rev()
                .max_by_key(|(_, p)| p.rel.len());
            match project {
                Some((pkey, place)) => {
                    if self.collapsed.remove(&pkey) {
                        self.expansion += 1;
                    }
                    if multi_root && self.collapsed.remove(&Key::new(key.root, "/r")) {
                        self.expansion += 1;
                    }
                    Some(place)
                }
                None => {
                    if multi_root && self.collapsed.remove(&Key::new(key.root, "/r")) {
                        self.expansion += 1;
                    }
                    // Outside every project: the folder's own row, when
                    // the view shows one.
                    let covered = self.items.iter().any(|i| {
                        i.kind == Kind::Project
                            && i.place.as_ref().is_some_and(|p| p.root == key.root)
                    });
                    if covered {
                        None
                    } else {
                        Some(Key::new(key.root, ""))
                    }
                }
            }
        } else {
            None
        };
        let mut parent = key.parent();
        while let Some(p) = parent {
            if floor.as_ref() == Some(&p) {
                break;
            }
            let shown_root = p.rel.is_empty() && (multi_root || self.view == View::Project);
            if (!p.rel.is_empty() || shown_root) && self.expanded.insert(p.clone()) {
                self.expansion += 1;
            }
            parent = p.parent();
        }
    }

    /// Follow Active File: when the active document changed, select its
    /// row (opening only the folders above it) and scroll to it, leaving
    /// keyboard focus where it is.
    pub fn follow_active(&mut self, ide: &Ide, active: Option<DocumentId>) {
        if !self.follow || active == self.followed {
            self.followed = active;
            return;
        }
        self.followed = active;
        let Some(doc) = active.and_then(|d| ide.document(d)) else {
            return;
        };
        let key = match Key::from_local(ide, &doc.path).filter(|_| !doc.untitled) {
            Some(key) => key,
            None if self.view == View::Open => match self.items.iter().find(|i| i.doc == active) {
                Some(item) => item.key.clone(),
                None => return,
            },
            None => return,
        };
        self.show_path(&key, ide.roots().len() > 1);
        self.focus = Some(key);
        self.scroll_requested = true;
    }

    /// Reveal Active File: as following, once, and focus the row.
    pub fn reveal_active(&mut self, ide: &Ide, active: Option<DocumentId>) {
        let follow = std::mem::replace(&mut self.follow, true);
        self.followed = None;
        self.follow_active(ide, active);
        self.follow = follow;
        if self.scroll_requested {
            self.scroll_requested = false;
            self.focus_requested = true;
        }
    }
}

/// What the focused and open-files views read of the projects: the
/// discovery state and the project model's generation and freshness
/// (P4-007), so a frame compares numbers instead of copying the model.
fn projects_fingerprint(ide: &Ide) -> u64 {
    use std::hash::{Hash, Hasher};
    let mut h = std::collections::hash_map::DefaultHasher::new();
    match ide.projects() {
        ProjectsState::NotRequested => 0u8.hash(&mut h),
        ProjectsState::Discovering => 1u8.hash(&mut h),
        ProjectsState::Failed(why) => (2u8, why).hash(&mut h),
        ProjectsState::Ready(_) => 3u8.hash(&mut h),
    }
    let model = ide.project_model();
    (model.generation, model.freshness.label()).hash(&mut h);
    // Evaluation progress changes no generation (P4-008).
    for p in &model.projects {
        let status = ide.project_evaluation(p.id());
        std::mem::discriminant(&status).hash(&mut h);
        // Read after discovery, on a worker of their own.
        for f in ide.project_frameworks(p.id()) {
            (&f.id, &f.version).hash(&mut h);
        }
    }
    h.finish()
}

/// The open documents in tab order, each once, with whether it is pinned
/// in any group.
fn open_documents(ide: &Ide, tabs: &Groups<super::shell::TabKey>) -> Vec<OpenDoc> {
    let mut out: Vec<OpenDoc> = Vec::new();
    for group in &tabs.groups {
        for key in &group.tabs {
            let Some(doc) = key.document() else {
                continue;
            };
            let pinned = group.pinned.contains(key);
            if let Some(entry) = out.iter_mut().find(|e| e.0 == doc) {
                entry.2 |= pinned;
            } else if let Some(d) = ide.document(doc) {
                out.push((doc, d.path.clone(), pinned));
            }
        }
    }
    out
}

impl Key {
    /// The local path the core uses for this place, while the core works
    /// on local paths (the one crossing, as `resources::to_local`).
    pub fn to_local(&self, ide: &Ide) -> Option<std::path::PathBuf> {
        if self.is_logical() {
            return None;
        }
        let root = ide.roots().iter().find(|r| r.id() == self.root)?;
        let mut path = root.root().to_path_buf();
        path.extend(self.rel.split('/').filter(|p| !p.is_empty()));
        Some(path)
    }

    /// The place of a local path the core reports, inside a workspace
    /// folder.
    pub fn from_local(ide: &Ide, path: &std::path::Path) -> Option<Key> {
        let root = ide
            .roots()
            .iter()
            .filter(|r| path.starts_with(r.root()))
            .max_by_key(|r| r.root().components().count())?;
        let rel = path.strip_prefix(root.root()).ok()?;
        let parts: Vec<&str> = rel
            .components()
            .map(|c| c.as_os_str().to_str())
            .collect::<Option<_>>()?;
        Some(Key::new(root.id(), parts.join("/")))
    }
}

/// What the workbench shows of a workspace folder.
pub fn root_row(ide: &Ide, id: RootId) -> RootRow<RootId> {
    let root = ide.roots().iter().find(|r| r.id() == id);
    RootRow {
        id,
        label: root.map(|r| r.label().to_string()).unwrap_or_default(),
        trusted: root.is_some_and(|r| r.trust().is_trusted()),
        sharing: ide
            .root_permission(id, Permission::ExternalSharing)
            .is_some_and(|p| p.is_granted()),
    }
}

/// Every folder of the workspace, in order.
pub fn root_rows(ide: &Ide) -> Vec<RootRow<RootId>> {
    ide.roots().iter().map(|r| root_row(ide, r.id())).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keys_know_their_parents_and_what_they_contain() {
        let a = Key::new(RootId(1), "src/model");
        assert_eq!(a.parent(), Some(Key::new(RootId(1), "src")));
        assert_eq!(
            Key::new(RootId(1), "src").parent(),
            Some(Key::new(RootId(1), ""))
        );
        assert_eq!(Key::new(RootId(1), "").parent(), None);
        assert!(a.within(&Key::new(RootId(1), "src")));
        assert!(a.within(&Key::new(RootId(1), "")));
        assert!(!a.within(&Key::new(RootId(2), "")));
        assert!(!Key::new(RootId(1), "srcx").within(&Key::new(RootId(1), "src")));
        // `parentOf` of `Explorer.tsx`.
        assert_eq!(parent_of("a/b/c.rs"), "a/b");
        assert_eq!(parent_of("c.rs"), "");
    }

    #[test]
    fn collapsing_a_folder_collapses_what_is_inside() {
        let mut e = Explorer::default();
        let src = Key::new(RootId(1), "src");
        let inner = Key::new(RootId(1), "src/model");
        let other = Key::new(RootId(1), "docs");
        e.toggle(&src, Some(true));
        e.toggle(&inner, Some(true));
        e.toggle(&other, None);
        e.toggle(&src, Some(false));
        assert!(!e.is_expanded(&inner));
        assert!(e.is_expanded(&other));
        // Asking for the state it is in changes nothing.
        let n = e.expansion;
        e.toggle(&other, Some(true));
        assert_eq!(e.expansion, n);
    }

    #[test]
    fn badges_read_like_the_webview() {
        assert_eq!(change_mark("modified"), ("M", "Modified"));
        assert_eq!(change_mark("conflicted").0, "!");
        assert_eq!(badge_title("added", true, &[]), "Contains added files");
        assert_eq!(
            badge_title("modified", false, &["staged".into()]),
            "Modified (staged)"
        );
    }

    #[test]
    fn reveal_expands_the_folders_above() {
        let mut e = Explorer::new(View::Files);
        e.reveal(Key::new(RootId(1), "a/b/c.rs"), false);
        assert!(e.is_expanded(&Key::new(RootId(1), "a")));
        assert!(e.is_expanded(&Key::new(RootId(1), "a/b")));
        assert!(!e.is_expanded(&Key::new(RootId(1), "")));
        e.reveal(Key::new(RootId(1), "x.rs"), true);
        assert!(e.is_expanded(&Key::new(RootId(1), "")));
    }
}
