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

use std::collections::HashSet;

use ide_core::Ide;
use ide_core::documents::DocumentId;
use ide_core::trust::Permission;
use ide_core::workspace::{NodeId, NodeKind, RootId};

use super::roots::{RootRow, root_badge};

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
}

impl Row {
    /// The name assistive technology reads: the name and its states.
    pub fn accessible_name(&self) -> String {
        let mut name = self.name.clone();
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

#[derive(Debug, Clone, Copy)]
struct Flat {
    root: usize,
    node: NodeId,
    depth: u16,
}

/// The Explorer's own state: what is expanded and focused, and the
/// flattened rows.
#[derive(Debug, Default)]
pub struct Explorer {
    expanded: HashSet<Key>,
    focus: Option<Key>,
    /// Index of the focused row when last found (a hint, checked).
    focus_hint: usize,
    flat: Vec<Flat>,
    stamp: Option<Vec<u64>>,
    expansion: u64,
    /// Times the rows were flattened since start (a hidden Explorer
    /// flattens nothing).
    pub flattens: u64,
    /// Focus moved by a key or [`Explorer::reveal`]: the host scrolls the
    /// focused row into view, gives it keyboard focus and clears this.
    pub focus_requested: bool,
}

impl Explorer {
    /// Whether a folder is expanded.
    pub fn is_expanded(&self, key: &Key) -> bool {
        self.expanded.contains(key)
    }

    /// Expand or collapse a folder (`open` None toggles). Collapsing a
    /// folder collapses everything inside it.
    pub fn toggle(&mut self, key: &Key, open: Option<bool>) {
        let is_open = self.expanded.contains(key);
        let want = open.unwrap_or(!is_open);
        if want == is_open {
            return;
        }
        if want {
            self.expanded.insert(key.clone());
        } else {
            self.expanded.retain(|k| !k.within(key));
        }
        self.expansion += 1;
    }

    /// Forget expansion and focus of a folder of the workspace that went
    /// away, and of entries that no longer exist.
    pub fn retain_roots(&mut self, ide: &Ide) {
        let before = self.expanded.len();
        self.expanded
            .retain(|k| ide.roots().iter().any(|r| r.id() == k.root));
        if self.expanded.len() != before {
            self.expansion += 1;
        }
        if self
            .focus
            .as_ref()
            .is_some_and(|f| !ide.roots().iter().any(|r| r.id() == f.root))
        {
            self.focus = None;
        }
    }

    /// Bring the rows up to date with the core's trees. Returns the
    /// folders that are expanded but not read yet, for the host to ask the
    /// core to read (`Ide::expand_root_directory`).
    pub fn refresh(&mut self, ide: &Ide) -> Vec<(RootId, NodeId)> {
        let mut stamp = vec![ide.roots_generation(), self.expansion];
        stamp.extend(ide.roots().iter().map(|r| r.tree.version()));
        if self.stamp.as_ref() == Some(&stamp) {
            return Vec::new();
        }
        self.stamp = Some(stamp);
        self.flattens += 1;
        let mut load = Vec::new();
        self.flat.clear();
        let multi = ide.roots().len() > 1;
        for (index, root) in ide.roots().iter().enumerate() {
            let tree = &root.tree;
            let top = Key::new(root.id(), "");
            let mut pending: Vec<(NodeId, u16, Key)> = Vec::new();
            if multi {
                self.flat.push(Flat {
                    root: index,
                    node: tree.root(),
                    depth: 0,
                });
                if !self.expanded.contains(&top) {
                    continue;
                }
            }
            let root_node = tree.node(tree.root());
            match &root_node.children {
                None if !root_node.loading => load.push((root.id(), tree.root())),
                None => {}
                Some(children) => pending.extend(
                    children
                        .iter()
                        .rev()
                        .map(|c| (*c, u16::from(multi), top.clone())),
                ),
            }
            while let Some((id, depth, parent)) = pending.pop() {
                let node = tree.node(id);
                self.flat.push(Flat {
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
        load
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
        let flat = self.flat.get(i)?;
        let root = ide.roots().get(flat.root)?;
        let node = root.tree.node(flat.node);
        let rel = node.path.strip_prefix(root.root()).ok()?;
        let parts: Vec<&str> = rel
            .components()
            .map(|c| c.as_os_str().to_str())
            .collect::<Option<_>>()?;
        Some(Key::new(root.id(), parts.join("/")))
    }

    /// The row index of `key`, if shown.
    pub fn index_of(&self, ide: &Ide, key: &Key) -> Option<usize> {
        if self.key_of(ide, self.focus_hint).as_ref() == Some(key) {
            return Some(self.focus_hint);
        }
        // Compare nodes' paths in place, as bytes: building every row's
        // key costs a quarter of a second at a million rows, comparing
        // paths by component a third of that (`explorer_scale`).
        let index = ide.roots().iter().position(|r| r.id() == key.root)?;
        let tree = &ide.roots()[index].tree;
        let path = key.to_local(ide)?;
        self.flat
            .iter()
            .position(|f| f.root == index && tree.node(f.node).path.as_os_str() == path.as_os_str())
    }

    /// Everything a host draws for row `i`. `active` is the active editor's
    /// document.
    pub fn row(&self, ide: &Ide, i: usize, active: Option<DocumentId>) -> Option<Row> {
        let flat = self.flat.get(i)?;
        let root = ide.roots().get(flat.root)?;
        let node = root.tree.node(flat.node);
        let key = self.key_of(ide, i)?;
        let is_root = key.rel.is_empty();
        let folder = node.kind == NodeKind::Directory;
        let open_doc = ide.documents().find(|d| d.path == node.path);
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
            depth: usize::from(flat.depth),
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
            focused: self.focus.as_ref() == Some(&key),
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
        let folder = self
            .flat
            .get(at)
            .and_then(|f| ide.roots().get(f.root).map(|r| r.tree.node(f.node).kind))
            == Some(NodeKind::Directory);
        let last = self.flat.len().saturating_sub(1);
        match nav {
            Nav::Down => self.move_to(ide, (at + 1).min(last)),
            Nav::Up => self.move_to(ide, at.saturating_sub(1)),
            Nav::Home => self.move_to(ide, 0),
            Nav::End => self.move_to(ide, last),
            Nav::PageDown(n) => self.move_to(ide, (at + n.max(1)).min(last)),
            Nav::PageUp(n) => self.move_to(ide, at.saturating_sub(n.max(1))),
            Nav::Right if folder => {
                if self.expanded.contains(&key) {
                    self.move_to(ide, (at + 1).min(last))
                } else {
                    self.toggle(&key, Some(true));
                    self.focus = Some(key);
                    Run::Moved
                }
            }
            Nav::Right => Run::Nothing,
            Nav::Left => {
                if folder && self.expanded.contains(&key) {
                    self.toggle(&key, Some(false));
                    self.focus = Some(key);
                    Run::Moved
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
            Nav::Enter => Run::Open(key),
            Nav::Menu => Run::Menu(key),
        }
    }

    /// Expand every folder above `key` so that it is shown, and focus it.
    pub fn reveal(&mut self, key: Key, multi_root: bool) {
        let mut parent = key.parent();
        while let Some(p) = parent {
            if (!p.rel.is_empty() || multi_root) && self.expanded.insert(p.clone()) {
                self.expansion += 1;
            }
            parent = p.parent();
        }
        self.focus = Some(key);
        self.focus_requested = true;
    }
}

impl Key {
    /// The local path the core uses for this place, while the core works
    /// on local paths (the one crossing, as `resources::to_local`).
    pub fn to_local(&self, ide: &Ide) -> Option<std::path::PathBuf> {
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
        let mut e = Explorer::default();
        e.reveal(Key::new(RootId(1), "a/b/c.rs"), false);
        assert!(e.is_expanded(&Key::new(RootId(1), "a")));
        assert!(e.is_expanded(&Key::new(RootId(1), "a/b")));
        assert!(!e.is_expanded(&Key::new(RootId(1), "")));
        e.reveal(Key::new(RootId(1), "x.rs"), true);
        assert!(e.is_expanded(&Key::new(RootId(1), "")));
    }
}
