//! Compiled artifact inspection (Phase 3 021).
//!
//! An [`ArtifactProvider`] reads one kind of artifact (an archive, an
//! assembly, a class file, an object file) from bytes the host has already
//! read within its limits, and returns owned data: a metadata tree,
//! searchable symbols and read-only [`VirtualDocument`]s with optional
//! mappings back to sources. Providers never run, load or import what they
//! inspect, and never touch the file system; external tools, when a later
//! provider needs one, are supervised by the host.
//!
//! The [`Registry`] admits providers by contract id and version
//! ([`model::CONTRACT_ID`] 1.2), whatever their origin; the built-in
//! [`ArchiveProvider`] registers through it like any other. Search and
//! comparison are pure functions over results.

#![forbid(unsafe_code)]

pub mod archive;
mod archive_provider;
pub mod listing;
pub mod model;
mod registry;

use std::fmt;

pub use archive_provider::ArchiveProvider;
pub use ide_contracts::CancelToken;
pub use listing::{
    BuildProfile, FunctionChange, LISTING_KEY, ListingInput, ListingKindInfo, ListingOutput,
    ListingPlan, ListingProvider, ListingRequest,
};
pub use model::*;
pub use registry::{Refusal, Registration, Registry};

/// Reads one kind of artifact. Every method is a content query
/// ([`model::INSPECT_ACCESS`]); none writes, runs or loads anything.
pub trait ArtifactProvider: Send + Sync + fmt::Debug {
    /// Local id (`archive`); the registry qualifies it with its origin.
    fn id(&self) -> &str;
    fn label(&self) -> &str;
    /// The contract version this provider was written for.
    fn contract_version(&self) -> ide_contracts::ContractVersion {
        CONTRACT_VERSION
    }
    /// Whether this provider reads the artifact, from its name and first
    /// bytes.
    fn sniff(&self, probe: &Probe<'_>) -> bool;
    /// Names of files beside the artifact to read with it (for example
    /// `Lib.pdb` for `Lib.dll`). At most four are read; missing ones are
    /// skipped.
    fn companions(&self, name: &str) -> Vec<String> {
        let _ = name;
        Vec::new()
    }
    fn inspect(&self, input: &ArtifactInput, budget: &Budget) -> Result<Inspection, ArtifactError>;
    /// One virtual document named by a key from the inspection.
    fn document(
        &self,
        input: &ArtifactInput,
        key: &str,
        budget: &Budget,
    ) -> Result<VirtualDocument, ArtifactError>;
    /// One picture of the inspection, drawn within the request's size.
    fn picture(
        &self,
        _input: &ArtifactInput,
        _request: &PictureRequest,
        _budget: &Budget,
    ) -> Result<Picture, ArtifactError> {
        Err(ArtifactError::Unsupported(
            "this inspector draws no pictures".into(),
        ))
    }
    /// A plain font file (TrueType or OpenType) of font `index` of the
    /// inspection alone, for the frontend's text engine: the artifact
    /// itself, or made from what it holds. At most as large as an artifact
    /// may be.
    fn font_file(
        &self,
        _input: &ArtifactInput,
        _index: u32,
        _budget: &Budget,
    ) -> Result<std::sync::Arc<[u8]>, ArtifactError> {
        Err(ArtifactError::Unsupported(
            "this inspector has no font".into(),
        ))
    }
}

/// One search hit.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Hit {
    Symbol {
        index: usize,
    },
    Node {
        index: usize,
    },
    /// A line of a virtual document (1-based) and the byte column.
    Line {
        line: u32,
        column: usize,
    },
}

/// Symbols then tree nodes whose name contains `query` (case-insensitive),
/// at most `limit`.
pub fn search(inspection: &Inspection, query: &str, limit: usize) -> Vec<Hit> {
    let needle = query.to_lowercase();
    if needle.is_empty() {
        return Vec::new();
    }
    let symbols = inspection
        .symbols
        .iter()
        .enumerate()
        .filter(|(_, s)| s.name.to_lowercase().contains(&needle))
        .map(|(index, _)| Hit::Symbol { index });
    let nodes = inspection
        .nodes
        .iter()
        .enumerate()
        .filter(|(_, n)| n.label.to_lowercase().contains(&needle))
        .map(|(index, _)| Hit::Node { index });
    symbols.chain(nodes).take(limit).collect()
}

/// Lines of a virtual document containing `query` (case-insensitive), for
/// finding an instruction or a name in decompiled or disassembled text.
pub fn search_document(document: &VirtualDocument, query: &str, limit: usize) -> Vec<Hit> {
    let needle = query.to_lowercase();
    if needle.is_empty() {
        return Vec::new();
    }
    document
        .text
        .lines()
        .enumerate()
        .filter_map(|(i, line)| {
            let column = line.to_lowercase().find(&needle)?;
            Some(Hit::Line {
                line: u32::try_from(i + 1).unwrap_or(u32::MAX),
                column,
            })
        })
        .take(limit)
        .collect()
}

/// What changed between two inspections of the same kind: tree paths
/// added, removed, or with a different detail (for example a size).
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Comparison {
    pub added: Vec<String>,
    pub removed: Vec<String>,
    /// Path, old detail, new detail.
    pub changed: Vec<(String, String, String)>,
    /// Summary values that differ: name, old, new.
    pub summary: Vec<(String, String, String)>,
    /// More differences than `limit`.
    pub truncated: bool,
}

/// Compare two inspections by tree path (labels joined by `/`), at most
/// `limit` differences.
pub fn compare(old: &Inspection, new: &Inspection, limit: usize) -> Comparison {
    use std::collections::BTreeMap;
    fn paths(i: &Inspection) -> BTreeMap<String, String> {
        let mut stack: Vec<&str> = Vec::new();
        let mut out = BTreeMap::new();
        for node in &i.nodes {
            stack.truncate(usize::from(node.depth));
            stack.push(&node.label);
            out.insert(stack.join("/"), node.detail.clone().unwrap_or_default());
        }
        out
    }
    let (a, b) = (paths(old), paths(new));
    let mut c = Comparison::default();
    let mut count = 0usize;
    let mut room = |c: &mut Comparison| {
        count += 1;
        if count > limit {
            c.truncated = true;
            false
        } else {
            true
        }
    };
    for (path, detail) in &b {
        match a.get(path) {
            None if room(&mut c) => c.added.push(path.clone()),
            Some(old) if old != detail && room(&mut c) => {
                c.changed.push((path.clone(), old.clone(), detail.clone()));
            }
            _ => {}
        }
    }
    for path in a.keys() {
        if !b.contains_key(path) && room(&mut c) {
            c.removed.push(path.clone());
        }
    }
    let old_summary: BTreeMap<_, _> = old.summary.iter().cloned().collect();
    for (name, value) in &new.summary {
        let before = old_summary.get(name).cloned().unwrap_or_default();
        if &before != value && room(&mut c) {
            c.summary.push((name.clone(), before, value.clone()));
        }
    }
    c
}
