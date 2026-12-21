//! Hierarchy trees (P4-012): callers, callees, supertypes and subtypes of
//! the symbol at the caret as a tree whose levels are asked for one at a
//! time, when the person expands a node.
//!
//! Every level comes from the language server: Sorite never infers a
//! call or an inheritance relation from text. The first request
//! (`prepare…Hierarchy`) finds the server's item at the caret; each
//! expansion sends that node's item back to the same server for its next
//! level. Nothing is asked while no tree is open.
//!
//! Bounds: at most [`MAX_NODES`] nodes in a tree, [`MAX_CHILDREN`]
//! children kept per node (the node says when more were cut), and
//! [`MAX_IN_FLIGHT`] expansions waiting at once (a further expansion is
//! refused with a message, never queued without bound). A node whose item
//! is already one of its ancestors is marked recursive and not expanded.
//! An answer from a server that restarted since the tree was made, or
//! after the workspace or its permissions changed, is dropped and the
//! node says why.

use std::collections::HashMap;
use std::path::PathBuf;

use ide_languages::lsp::lsp_types::{self, Uri};
use ide_languages::lsp::semantic::{SemanticOp, SemanticRequest, SemanticResponse};
use ide_languages::lsp::{ServiceKey, uri_to_path};
use ide_text::Utf16Position;

use super::Hierarchy;
use super::source_origin::SourceOrigin;
use crate::Ide;
use crate::documents::DocumentId;

/// Nodes kept in one tree.
pub const MAX_NODES: usize = 2_000;
/// Children kept for one node.
pub const MAX_CHILDREN: usize = 200;
/// Expansions waiting for their server at once.
pub const MAX_IN_FLIGHT: usize = 8;

/// The next level of a node.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Children {
    /// Not asked yet (asked when the node is expanded).
    Unasked,
    Loading,
    /// Indexes into [`HierarchyTree::nodes`], in the server's order.
    Ready(Vec<usize>),
    Failed(String),
}

/// One item of a hierarchy: a function or method, or a type.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HierarchyNode {
    pub parent: Option<usize>,
    pub depth: usize,
    pub name: String,
    /// The server's detail (a signature, a container).
    pub detail: Option<String>,
    /// `function`, `method`, `class`, `interface`…
    pub kind: &'static str,
    /// The item's file; `None` for a provider document that is not a file
    /// (the URI is then in `uri`).
    pub path: Option<PathBuf>,
    pub uri: String,
    /// Where the item's name is (zero-based line, UTF-16 column).
    pub position: Utf16Position,
    /// Call sites: in this node's file for callers, in the parent's file
    /// for callees. Empty for types.
    pub call_sites: Vec<Utf16Position>,
    /// Workspace, generated or dependency source.
    pub origin: SourceOrigin,
    pub children: Children,
    /// The server gave more than [`MAX_CHILDREN`] children.
    pub cut: bool,
    /// The item is one of its own ancestors: not expanded again.
    pub recursive: bool,
}

impl HierarchyNode {
    /// Whether expanding it can show anything.
    pub fn expandable(&self) -> bool {
        !self.recursive && !matches!(&self.children, Children::Ready(c) if c.is_empty())
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TreeStatus {
    /// Asking the server for the item at the caret.
    Preparing,
    Ready,
    /// No item at the caret, or the server failed.
    Failed(String),
}

/// A hierarchy tree as frontends show it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HierarchyTree {
    pub kind: Hierarchy,
    /// The server that answers (its id).
    pub server: String,
    pub status: TreeStatus,
    /// Node 0 is the item at the caret, once prepared.
    pub nodes: Vec<HierarchyNode>,
    /// [`MAX_NODES`] was reached: further children are not kept.
    pub full: bool,
    /// The project's explicit selections that the server does not apply
    /// (results follow its default), as a sentence.
    pub context: Option<String>,
    /// Changes whenever the tree changes (for frontends' caches).
    pub version: u64,
}

impl HierarchyTree {
    pub fn title(&self) -> &'static str {
        match self.kind {
            Hierarchy::IncomingCalls => "Callers",
            Hierarchy::OutgoingCalls => "Callees",
            Hierarchy::Supertypes => "Supertypes",
            Hierarchy::Subtypes => "Subtypes",
        }
    }

    /// The children of `node` that are loaded.
    pub fn children(&self, node: usize) -> &[usize] {
        match self.nodes.get(node).map(|n| &n.children) {
            Some(Children::Ready(c)) => c,
            _ => &[],
        }
    }

    /// Expansions still waiting for their server.
    pub fn loading(&self) -> usize {
        self.nodes
            .iter()
            .filter(|n| n.children == Children::Loading)
            .count()
    }
}

/// A server item kept to ask for its next level.
#[derive(Debug, Clone)]
enum Raw {
    Call(lsp_types::CallHierarchyItem),
    Type(lsp_types::TypeHierarchyItem),
}

impl Raw {
    fn identity(&self) -> (String, u32, u32, String) {
        let (uri, range, name) = match self {
            Raw::Call(i) => (&i.uri, i.selection_range, &i.name),
            Raw::Type(i) => (&i.uri, i.selection_range, &i.name),
        };
        (
            uri.as_str().to_owned(),
            range.start.line,
            range.start.character,
            name.clone(),
        )
    }
}

/// The subsystem-free state behind [`Ide::hierarchy`].
#[derive(Debug)]
pub(super) struct HierarchyState {
    tree: HierarchyTree,
    key: ServiceKey,
    /// The document the tree was asked from (its URI goes with requests).
    uri: Uri,
    generation: u64,
    epoch: u64,
    raw: Vec<Raw>,
    /// Requests in flight: tag -> the node expanded (`None` = prepare).
    pending: HashMap<u64, Option<usize>>,
}

impl Ide {
    /// Open a hierarchy tree for the symbol at the caret of `id`,
    /// replacing any open one. Its first level is asked at once; deeper
    /// levels when [`Ide::expand_hierarchy_node`] is called.
    pub fn open_hierarchy(&mut self, id: DocumentId, kind: Hierarchy) -> Result<(), String> {
        let doc = self.documents.get(&id).ok_or("no document")?;
        let p = doc.text.char_to_utf16(doc.selection.head);
        let position = lsp_types::Position::new(p.line, p.character);
        let request = match kind {
            Hierarchy::IncomingCalls | Hierarchy::OutgoingCalls => {
                SemanticRequest::PrepareCallHierarchy { position }
            }
            Hierarchy::Supertypes | Hierarchy::Subtypes => {
                SemanticRequest::PrepareTypeHierarchy { position }
            }
        };
        let path = doc.path.clone();
        let (key, uri) = self.semantic_target(id, request.op())?;
        self.close_hierarchy();
        self.next_tag += 1;
        let tag = self.next_tag;
        let generation = self
            .services
            .request(&key, &uri, &request, tag)
            .map_err(|err| err.to_string())?;
        let context = self.projects_of(&path).first().and_then(|project| {
            let name = self.project(project).map(|p| p.root.clone())?;
            let label = name
                .file_name()
                .map(|n| n.to_string_lossy().into_owned())
                .unwrap_or_else(|| project.clone());
            self.semantic_context(project).note(&label)
        });
        self.semantic.hierarchy = Some(HierarchyState {
            tree: HierarchyTree {
                kind,
                server: key.server_id.clone(),
                status: TreeStatus::Preparing,
                nodes: Vec::new(),
                full: false,
                context,
                version: 1,
            },
            key,
            uri,
            generation,
            epoch: self.permission_epoch,
            raw: Vec::new(),
            pending: HashMap::from([(tag, None)]),
        });
        self.semantic.touched = true;
        Ok(())
    }

    /// The open hierarchy tree.
    pub fn hierarchy(&self) -> Option<&HierarchyTree> {
        self.semantic.hierarchy.as_ref().map(|h| &h.tree)
    }

    /// Ask for the next level of `node` (once; a loaded, loading or
    /// recursive node is left as it is).
    pub fn expand_hierarchy_node(&mut self, node: usize) -> Result<(), String> {
        let state = self
            .semantic
            .hierarchy
            .as_mut()
            .ok_or("no hierarchy is open")?;
        let Some(n) = state.tree.nodes.get(node) else {
            return Err("no such node".into());
        };
        if n.recursive || !matches!(n.children, Children::Unasked | Children::Failed(_)) {
            return Ok(());
        }
        if state.tree.full {
            return Err(format!(
                "The hierarchy holds {MAX_NODES} items, its limit; open it again from a deeper item"
            ));
        }
        if state.pending.len() >= MAX_IN_FLIGHT {
            return Err("Still waiting for the language server; try again in a moment".into());
        }
        let request = match (&state.raw[node], state.tree.kind) {
            (Raw::Call(item), Hierarchy::IncomingCalls) => {
                SemanticRequest::IncomingCalls(Box::new(item.clone()))
            }
            (Raw::Call(item), _) => SemanticRequest::OutgoingCalls(Box::new(item.clone())),
            (Raw::Type(item), Hierarchy::Supertypes) => {
                SemanticRequest::Supertypes(Box::new(item.clone()))
            }
            (Raw::Type(item), _) => SemanticRequest::Subtypes(Box::new(item.clone())),
        };
        self.next_tag += 1;
        let tag = self.next_tag;
        let state = self.semantic.hierarchy.as_mut().expect("checked");
        match self.services.request(&state.key, &state.uri, &request, tag) {
            Ok(generation) if generation == state.generation => {
                state.pending.insert(tag, Some(node));
                state.tree.nodes[node].children = Children::Loading;
            }
            Ok(_) => {
                self.services.cancel(&state.key, tag);
                state.tree.nodes[node].children = Children::Failed(
                    "the language server restarted; open the hierarchy again".into(),
                );
            }
            Err(err) => state.tree.nodes[node].children = Children::Failed(err.to_string()),
        }
        state.tree.version += 1;
        self.semantic.touched = true;
        Ok(())
    }

    /// The same tree the other way (callers and callees, supertypes and
    /// subtypes) from the same item, without asking for the item again.
    pub fn reverse_hierarchy(&mut self) -> Result<(), String> {
        let state = self
            .semantic
            .hierarchy
            .as_mut()
            .ok_or("no hierarchy is open")?;
        if state.tree.status != TreeStatus::Ready || state.raw.is_empty() {
            return Err("The hierarchy is not ready yet".into());
        }
        for (tag, _) in state.pending.drain() {
            self.services.cancel(&state.key, tag);
        }
        let kind = match state.tree.kind {
            Hierarchy::IncomingCalls => Hierarchy::OutgoingCalls,
            Hierarchy::OutgoingCalls => Hierarchy::IncomingCalls,
            Hierarchy::Supertypes => Hierarchy::Subtypes,
            Hierarchy::Subtypes => Hierarchy::Supertypes,
        };
        let mut root = state.tree.nodes[0].clone();
        root.children = Children::Unasked;
        root.call_sites.clear();
        root.cut = false;
        state.tree.kind = kind;
        state.tree.nodes = vec![root];
        state.tree.full = false;
        state.tree.version += 1;
        state.raw.truncate(1);
        self.expand_hierarchy_node(0)
    }

    /// Open the place of `node` (its file, at its name).
    pub fn open_hierarchy_node(&mut self, node: usize) -> Vec<super::IdeEvent> {
        let mut events = Vec::new();
        let place = self
            .hierarchy()
            .and_then(|t| t.nodes.get(node))
            .and_then(|n| Some((n.path.clone()?, n.position)));
        match place {
            Some((path, position)) => self.go_to_path(&path, position, &mut events),
            None => events.push(super::IdeEvent::Notice(super::Notice::Info(
                "This item is not in a file Sorite can open".into(),
            ))),
        }
        events
    }

    /// Close the tree and cancel what it still waits for.
    pub fn close_hierarchy(&mut self) {
        if let Some(state) = self.semantic.hierarchy.take() {
            for tag in state.pending.keys() {
                self.services.cancel(&state.key, *tag);
            }
            self.semantic.touched = true;
        }
    }

    /// Whether `tag` is a request of the open tree.
    pub(super) fn owns_hierarchy_tag(&self, tag: u64) -> bool {
        self.semantic
            .hierarchy
            .as_ref()
            .is_some_and(|h| h.pending.contains_key(&tag))
    }

    /// An answer for the open tree.
    pub(super) fn finish_hierarchy(
        &mut self,
        tag: u64,
        op: SemanticOp,
        generation: u64,
        result: Result<SemanticResponse, String>,
    ) {
        let epoch = self.permission_epoch;
        let Some(state) = self.semantic.hierarchy.as_mut() else {
            return;
        };
        let Some(node) = state.pending.remove(&tag) else {
            return;
        };
        self.semantic.touched = true;
        state.tree.version += 1;
        let stale = if epoch != state.epoch {
            Some("the workspace or its permissions changed; open the hierarchy again")
        } else if generation != state.generation {
            Some("the language server restarted; open the hierarchy again")
        } else {
            None
        };
        let result = match (stale, result) {
            (Some(why), _) => Err(why.to_owned()),
            (None, Err(err)) => Err(err),
            (None, Ok(response)) => Ok(response),
        };
        let Some(node) = node else {
            // The item at the caret.
            let item = match result {
                Ok(SemanticResponse::CallItems(items)) => items.into_iter().next().map(Raw::Call),
                Ok(SemanticResponse::TypeItems(items)) => items.into_iter().next().map(Raw::Type),
                Ok(_) => {
                    state.tree.status =
                        TreeStatus::Failed("unexpected language server answer".into());
                    return;
                }
                Err(err) => {
                    state.tree.status = TreeStatus::Failed(err);
                    return;
                }
            };
            let Some(item) = item else {
                let what = match state.tree.kind {
                    Hierarchy::IncomingCalls | Hierarchy::OutgoingCalls => "call",
                    Hierarchy::Supertypes | Hierarchy::Subtypes => "type",
                };
                state.tree.status = TreeStatus::Failed(format!("No {what} hierarchy at the caret"));
                return;
            };
            let root = self.hierarchy_node(&item, None, 0, Vec::new());
            let state = self.semantic.hierarchy.as_mut().expect("checked");
            state.tree.nodes.push(root);
            state.raw.push(item);
            state.tree.status = TreeStatus::Ready;
            // The first level comes at once.
            let _ = self.expand_hierarchy_node(0);
            return;
        };
        let children: Vec<(Raw, Vec<lsp_types::Range>)> = match (op, result) {
            (_, Err(err)) => {
                state.tree.nodes[node].children = Children::Failed(err);
                return;
            }
            (
                SemanticOp::IncomingCalls | SemanticOp::OutgoingCalls,
                Ok(SemanticResponse::CallEdges(edges)),
            ) => edges
                .into_iter()
                .map(|e| (Raw::Call(e.item), e.ranges))
                .collect(),
            (
                SemanticOp::Supertypes | SemanticOp::Subtypes,
                Ok(SemanticResponse::TypeItems(items)),
            ) => items
                .into_iter()
                .map(|i| (Raw::Type(i), Vec::new()))
                .collect(),
            _ => {
                state.tree.nodes[node].children =
                    Children::Failed("unexpected language server answer".into());
                return;
            }
        };
        let cut = children.len() > MAX_CHILDREN;
        let ancestors: Vec<(String, u32, u32, String)> = {
            let mut out = Vec::new();
            let mut at = Some(node);
            while let Some(i) = at {
                out.push(state.raw[i].identity());
                at = state.tree.nodes[i].parent;
            }
            out
        };
        let depth = state.tree.nodes[node].depth + 1;
        let mut made = Vec::new();
        for (raw, ranges) in children.into_iter().take(MAX_CHILDREN) {
            let state = self.semantic.hierarchy.as_ref().expect("checked");
            if state.tree.nodes.len() + made.len() >= MAX_NODES {
                break;
            }
            let sites = ranges.iter().map(|r| super::to_utf16(r.start)).collect();
            let mut child = self.hierarchy_node(&raw, Some(node), depth, sites);
            child.recursive = ancestors.contains(&raw.identity());
            made.push((child, raw));
        }
        let state = self.semantic.hierarchy.as_mut().expect("checked");
        let mut ids = Vec::with_capacity(made.len());
        for (child, raw) in made {
            ids.push(state.tree.nodes.len());
            state.tree.nodes.push(child);
            state.raw.push(raw);
        }
        if state.tree.nodes.len() >= MAX_NODES {
            state.tree.full = true;
        }
        let n = &mut state.tree.nodes[node];
        n.cut = cut;
        n.children = Children::Ready(ids);
    }

    fn hierarchy_node(
        &self,
        raw: &Raw,
        parent: Option<usize>,
        depth: usize,
        call_sites: Vec<Utf16Position>,
    ) -> HierarchyNode {
        let (name, detail, kind, uri, range) = match raw {
            Raw::Call(i) => (&i.name, &i.detail, i.kind, &i.uri, i.selection_range),
            Raw::Type(i) => (&i.name, &i.detail, i.kind, &i.uri, i.selection_range),
        };
        let path = uri_to_path(uri);
        let origin = path
            .as_deref()
            .map_or(SourceOrigin::Outside, |p| self.source_origin(p));
        HierarchyNode {
            parent,
            depth,
            name: name.chars().take(200).collect(),
            detail: detail.as_ref().map(|d| d.chars().take(200).collect()),
            kind: crate::symbols::kind_label(kind),
            path,
            uri: uri.as_str().chars().take(500).collect(),
            position: super::to_utf16(range.start),
            call_sites,
            origin,
            children: Children::Unasked,
            cut: false,
            recursive: false,
        }
    }
}
