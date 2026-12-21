//! The Hierarchy tool window (P4-012): the core's hierarchy tree
//! ([`ide_core::semantics::HierarchyTree`]) as rows to draw, with the
//! person's expanded nodes and selection. Expanding a node whose level
//! was not asked yet asks the core for it ([`Go::Expand`]); nothing is
//! asked for nodes the person does not open.
//!
//! The window is registered on the right dock and offered only while a
//! hierarchy is open (contextual visibility, unified UI U11).

use std::collections::HashSet;

use ide_core::semantics::{Children, HierarchyTree, TreeStatus};

use super::structure::Key;

/// The view's id in the shell's layout.
pub const HIERARCHY_VIEW: &str = "hierarchy";

/// What the host should do after an input.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Go {
    /// Ask the core for this node's next level.
    Expand(usize),
    /// Open the place of this node ([`ide_core::Ide::open_hierarchy_node`]).
    Open(usize),
}

/// One drawn row.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Row {
    pub node: usize,
    pub depth: usize,
    pub name: String,
    /// The kind, detail and place (`function · cart.rs:12`).
    pub detail: String,
    /// A state worth saying: loading, failed, recursive, cut, generated
    /// or dependency source.
    pub note: Option<String>,
    pub expandable: bool,
    pub expanded: bool,
}

/// What the window shows instead of rows.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Empty {
    NoTree,
    Preparing(String),
    Failed(String),
}

impl Empty {
    pub fn text(&self) -> String {
        match self {
            Empty::NoTree => {
                "Open a hierarchy from an editor (Show Incoming Calls, Show Subtypes…)".into()
            }
            Empty::Preparing(server) => format!("Asking {server}…"),
            Empty::Failed(why) => why.clone(),
        }
    }
}

/// The window's state.
#[derive(Debug, Default)]
pub struct HierarchyView {
    /// Identifies the tree the state belongs to (kind, root place).
    tree: Option<(String, String, u32, u32)>,
    expanded: HashSet<usize>,
    pub selected: Option<usize>,
}

fn identity(tree: &HierarchyTree) -> Option<(String, String, u32, u32)> {
    let root = tree.nodes.first()?;
    Some((
        tree.title().to_owned(),
        root.uri.clone(),
        root.position.line,
        root.position.character,
    ))
}

impl HierarchyView {
    /// Start over when the core's tree is a different one (a new query
    /// or the other direction): the root is expanded, nothing selected.
    pub fn sync(&mut self, tree: &HierarchyTree) {
        let id = identity(tree);
        if id != self.tree {
            self.tree = id;
            self.expanded = HashSet::from([0]);
            self.selected = tree.nodes.first().map(|_| 0);
        }
    }

    /// The visible rows, depth first, in the server's order.
    pub fn rows(&self, tree: &HierarchyTree) -> Result<Vec<Row>, Empty> {
        match &tree.status {
            TreeStatus::Preparing => return Err(Empty::Preparing(tree.server.clone())),
            TreeStatus::Failed(why) => return Err(Empty::Failed(why.clone())),
            TreeStatus::Ready => {}
        }
        let mut out = Vec::new();
        let mut stack = vec![0usize];
        while let Some(i) = stack.pop() {
            let Some(node) = tree.nodes.get(i) else {
                continue;
            };
            let expanded = self.expanded.contains(&i);
            let place = node.path.as_ref().map_or_else(
                || node.uri.clone(),
                |p| {
                    format!(
                        "{}:{}",
                        p.file_name()
                            .map_or_else(String::new, |n| n.to_string_lossy().into_owned()),
                        node.position.line + 1
                    )
                },
            );
            let mut detail = vec![node.kind.to_owned()];
            if let Some(d) = node.detail.as_deref().filter(|d| !d.is_empty()) {
                detail.push(d.to_owned());
            }
            detail.push(place);
            if node.call_sites.len() > 1 {
                detail.push(format!("{} calls", node.call_sites.len()));
            }
            let note = match &node.children {
                _ if node.recursive => Some("recursive".to_owned()),
                Children::Loading => Some("loading…".to_owned()),
                Children::Failed(why) => Some(why.clone()),
                Children::Ready(c) if node.cut => Some(format!("first {} shown", c.len())),
                _ => node.origin.label(),
            };
            out.push(Row {
                node: i,
                depth: node.depth,
                name: node.name.clone(),
                detail: detail.join(" · "),
                note,
                expandable: node.expandable(),
                expanded,
            });
            if expanded {
                for child in tree.children(i).iter().rev() {
                    stack.push(*child);
                }
            }
        }
        Ok(out)
    }

    /// Expand or collapse `node`; expanding a node not asked yet asks.
    pub fn toggle(&mut self, tree: &HierarchyTree, node: usize) -> Option<Go> {
        if self.expanded.remove(&node) {
            return None;
        }
        let n = tree.nodes.get(node)?;
        if !n.expandable() {
            return None;
        }
        self.expanded.insert(node);
        matches!(n.children, Children::Unasked | Children::Failed(_)).then_some(Go::Expand(node))
    }

    /// Open the place of `node`.
    pub fn open(&mut self, tree: &HierarchyTree, node: usize) -> Option<Go> {
        self.selected = Some(node);
        tree.nodes.get(node)?.path.as_ref()?;
        Some(Go::Open(node))
    }

    /// Keyboard navigation over the drawn rows: arrows move and fold,
    /// Enter opens.
    pub fn key(&mut self, tree: &HierarchyTree, rows: &[Row], key: Key) -> Option<Go> {
        let at = self
            .selected
            .and_then(|s| rows.iter().position(|r| r.node == s));
        let pick = |i: usize| rows.get(i).map(|r| r.node);
        match key {
            Key::Down => {
                self.selected = pick(at.map_or(0, |i| (i + 1).min(rows.len().saturating_sub(1))));
                None
            }
            Key::Up => {
                self.selected = pick(at.map_or(0, |i| i.saturating_sub(1)));
                None
            }
            Key::Home => {
                self.selected = pick(0);
                None
            }
            Key::End => {
                self.selected = pick(rows.len().saturating_sub(1));
                None
            }
            Key::Right => {
                let row = rows.get(at?)?;
                if row.expandable && !row.expanded {
                    self.toggle(tree, row.node)
                } else {
                    self.selected = tree.children(row.node).first().copied().or(self.selected);
                    None
                }
            }
            Key::Left => {
                let row = rows.get(at?)?;
                if row.expanded {
                    self.expanded.remove(&row.node);
                } else {
                    self.selected = tree.nodes.get(row.node)?.parent.or(self.selected);
                }
                None
            }
            Key::Enter => {
                let node = rows.get(at?)?.node;
                self.open(tree, node)
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use ide_core::semantics::{Hierarchy, HierarchyNode, SourceOrigin};
    use ide_core::text::Utf16Position;
    use std::path::PathBuf;

    fn node(name: &str, parent: Option<usize>, depth: usize, children: Children) -> HierarchyNode {
        HierarchyNode {
            parent,
            depth,
            name: name.into(),
            detail: None,
            kind: "function",
            path: Some(PathBuf::from(format!("/w/{name}.rs"))),
            uri: format!("file:///w/{name}.rs"),
            position: Utf16Position {
                line: 2,
                character: 3,
            },
            call_sites: Vec::new(),
            origin: SourceOrigin::Workspace,
            children,
            cut: false,
            recursive: false,
        }
    }

    fn tree() -> HierarchyTree {
        HierarchyTree {
            kind: Hierarchy::IncomingCalls,
            server: "fake".into(),
            status: TreeStatus::Ready,
            nodes: vec![
                node("helper", None, 0, Children::Ready(vec![1, 2])),
                node("main", Some(0), 1, Children::Unasked),
                node("other", Some(0), 1, Children::Ready(Vec::new())),
            ],
            full: false,
            context: None,
            version: 1,
        }
    }

    #[test]
    fn the_root_opens_expanded_and_deeper_levels_are_asked_on_expansion() {
        let tree = tree();
        let mut view = HierarchyView::default();
        view.sync(&tree);
        let rows = view.rows(&tree).unwrap();
        let names: Vec<&str> = rows.iter().map(|r| r.name.as_str()).collect();
        assert_eq!(names, ["helper", "main", "other"]);
        assert_eq!(rows[1].detail, "function · main.rs:3");
        // A leaf the server answered has nothing to expand.
        assert!(!rows[2].expandable);
        // Right on an unasked node asks for it.
        view.selected = Some(1);
        assert_eq!(view.key(&tree, &rows, Key::Right), Some(Go::Expand(1)));
        // Left collapses, Left again goes to the parent.
        let rows = view.rows(&tree).unwrap();
        assert_eq!(view.key(&tree, &rows, Key::Left), None);
        let rows = view.rows(&tree).unwrap();
        assert_eq!(view.key(&tree, &rows, Key::Left), None);
        assert_eq!(view.selected, Some(0));
        // Enter opens the place.
        let rows = view.rows(&tree).unwrap();
        assert!(matches!(
            view.key(&tree, &rows, Key::Enter),
            Some(Go::Open(0))
        ));
    }

    #[test]
    fn a_new_tree_resets_the_state_and_states_are_said() {
        let mut tree = tree();
        let mut view = HierarchyView::default();
        view.sync(&tree);
        view.toggle(&tree, 0);
        assert_eq!(view.rows(&tree).unwrap().len(), 1);
        tree.nodes[0].name = "other_root".into();
        tree.nodes[0].uri = "file:///w/x.rs".into();
        view.sync(&tree);
        assert_eq!(view.rows(&tree).unwrap().len(), 3);
        tree.nodes[1].children = Children::Loading;
        tree.nodes[2].recursive = true;
        let rows = view.rows(&tree).unwrap();
        assert_eq!(rows[1].note.as_deref(), Some("loading…"));
        assert_eq!(rows[2].note.as_deref(), Some("recursive"));
        tree.status = TreeStatus::Failed("No call hierarchy at the caret".into());
        assert_eq!(
            view.rows(&tree).unwrap_err().text(),
            "No call hierarchy at the caret"
        );
    }
}
