//! What depends on what, whoever says so (P4E-002, proposed ADR 0123):
//! projects, packages, types or functions with the relations between them,
//! in one form for every language and for every kind of relation.
//!
//! Layout, paths, comparison and export are written against this form, so
//! a new source gets them by filling it. Each relation says what it rests
//! on, and [`Graph::gaps`] says what the source could not tell: a graph is
//! never shown as if it were complete when it is not.
//!
//! Like every provider contract this one is data: it opens nothing and
//! runs nothing.

/// The version of this contract.
/// - 1.1: what is stored (P4E-015): [`NodeKind::Entity`],
///   [`Relation::ManyToOne`], [`Relation::OneToOne`], [`Relation::PartOf`].
/// - 1.2: components of user interfaces (P4E-031): [`NodeKind::Component`].
pub const VERSION: &str = "1.2";

/// What a node stands for.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Default)]
pub enum NodeKind {
    #[default]
    Project,
    /// A package that the workspace itself holds.
    Member,
    /// A package from outside.
    Package,
    Type,
    Function,
    /// Something that is stored, with its own identity or as a part.
    Entity,
    /// A part of a user interface.
    Component,
    /// Several nodes that are shown as one.
    Group,
}

impl NodeKind {
    pub fn label(self) -> &'static str {
        match self {
            Self::Project => "project",
            Self::Member => "member",
            Self::Package => "package",
            Self::Type => "type",
            Self::Function => "function",
            Self::Entity => "entity",
            Self::Component => "component",
            Self::Group => "group",
        }
    }
}

/// How the first node of an edge relates to the second.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Default)]
pub enum Relation {
    #[default]
    Uses,
    /// Only to develop and test it.
    Development,
    /// Only to build it.
    Build,
    Optional,
    /// Whoever uses it has to bring the other one.
    Provided,
    Calls,
    Extends,
    Implements,
    /// Each of the second can have many of the first.
    ManyToOne,
    OneToOne,
    /// It is stored with the other and goes with it.
    PartOf,
}

impl Relation {
    pub fn label(self) -> &'static str {
        match self {
            Self::Uses => "uses",
            Self::Development => "uses for development",
            Self::Build => "uses to build",
            Self::Optional => "can use",
            Self::Provided => "expects",
            Self::Calls => "calls",
            Self::Extends => "extends",
            Self::Implements => "implements",
            Self::ManyToOne => "many to one",
            Self::OneToOne => "one to one",
            Self::PartOf => "part of",
        }
    }
}

/// What a relation rests on.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Default)]
pub enum Basis {
    /// Written in a file by a person. Whether it is what gets used is open.
    #[default]
    Declared,
    /// Pinned by the last resolution.
    Locked,
    /// Said by the tool or the compiler that decides it.
    Resolved,
    /// Concluded from names or text. It may be wrong.
    Inferred,
}

impl Basis {
    pub fn label(self) -> &'static str {
        match self {
            Self::Declared => "declared",
            Self::Locked => "locked",
            Self::Resolved => "resolved",
            Self::Inferred => "inferred",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Node {
    /// Names the same thing in another graph of the same source, such as
    /// the one of an older revision. Once in a graph.
    pub key: String,
    /// Shown.
    pub name: String,
    pub kind: NodeKind,
    /// The layer or component that it belongs to.
    pub group: Option<String>,
    pub version: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Edge {
    pub from: usize,
    pub to: usize,
    pub relation: Relation,
    pub basis: Basis,
    /// What is asked for, as written (`^1.2`).
    pub asked: Option<String>,
}

/// Nodes and the relations between them.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Graph {
    pub nodes: Vec<Node>,
    pub edges: Vec<Edge>,
    /// What the source could not tell, in sentences.
    pub gaps: Vec<String>,
    /// A limit was reached: there is more than this.
    pub cut: bool,
}

impl Graph {
    /// The node with this key.
    pub fn find(&self, key: &str) -> Option<usize> {
        self.nodes.iter().position(|n| n.key == key)
    }

    /// Whether every edge names nodes and every key is there once.
    ///
    /// # Errors
    ///
    /// What is wrong.
    pub fn check(&self) -> Result<(), String> {
        let n = self.nodes.len();
        if let Some(e) = self.edges.iter().find(|e| e.from >= n || e.to >= n) {
            return Err(format!("a relation names node {} of {n}", e.from.max(e.to)));
        }
        let mut keys = std::collections::HashSet::with_capacity(n);
        match self.nodes.iter().find(|node| !keys.insert(&node.key)) {
            Some(node) => Err(format!("the key `{}` is there twice", node.key)),
            None => Ok(()),
        }
    }
}
