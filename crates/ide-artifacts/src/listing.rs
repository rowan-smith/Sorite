//! Listing providers (Phase 3 024 and 025): what a tool makes of one
//! source file, such as assembly from a compiler or bytecode from an
//! interpreter's own compiler.
//!
//! A [`ListingProvider`] knows a language: which listings a file can have
//! ([`ListingProvider::kinds`]), how to ask a tool for one
//! ([`ListingProvider::plan`]), and how to read what the tool wrote
//! ([`ListingProvider::read`]). The host resolves the tool, checks trust,
//! runs it supervised and bounded, and keeps the result as an artifact.
//! Like artifact providers, listing providers never touch the file system
//! and never run anything themselves.

use std::fmt;

use crate::{ArtifactError, Inspection, Limits, ToolArg, VirtualDocument};

/// The key of a listing's one document.
pub const LISTING_KEY: &str = "listing";

/// Optimisation profile of a listing (ignored by kinds without one).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum BuildProfile {
    /// No optimisation, full debug information.
    Debug,
    /// Optimised, with line information kept.
    Release,
}

impl BuildProfile {
    pub fn label(self) -> &'static str {
        match self {
            BuildProfile::Debug => "debug",
            BuildProfile::Release => "release",
        }
    }
}

/// What listing to make: a kind id the provider offers, and a profile.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct ListingRequest {
    pub kind: String,
    pub profile: BuildProfile,
}

impl ListingRequest {
    pub fn new(kind: impl Into<String>, profile: BuildProfile) -> Self {
        Self {
            kind: kind.into(),
            profile,
        }
    }
}

/// A listing a file can have.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ListingKindInfo {
    /// Stable id (`assembly`, `llvm-ir`, `mir`, `bytecode`).
    pub id: String,
    /// Shown to people (`assembly`, `LLVM IR`).
    pub label: String,
    /// Whether debug and release differ.
    pub profiles: bool,
}

/// What the host knows when planning: never a path.
#[derive(Debug, Clone, Copy)]
pub struct ListingInput<'a> {
    pub file_name: &'a str,
    pub request: &'a ListingRequest,
    /// The source text, when it is small enough to read (empty otherwise).
    pub text: &'a str,
    /// The nearest files named by [`ListingProvider::context_files`] in
    /// the source's folder or above it (inside the open folder): name and
    /// text.
    pub context: &'a [(String, String)],
}

/// One way to make a listing: a tool and its arguments.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ListingPlan {
    /// The tool id known to the toolchain probes (`rustc`, `python`).
    pub tool: String,
    /// [`ToolArg::Input`] is the source file's path. The tool must write
    /// the listing to its standard output and nothing to disk.
    pub args: Vec<ToolArg>,
    /// Environment variable prefixes the tool keeps (`RUSTUP_`).
    pub env_prefixes: Vec<String>,
    /// Facts shown in the summary (name, value).
    pub facts: Vec<(String, String)>,
}

/// What the tool wrote, bounded by the host.
#[derive(Debug, Clone)]
pub struct ListingOutput {
    pub text: String,
    /// The output was longer than the document limit and was cut.
    pub truncated: bool,
    pub title: String,
    /// The plan's facts and the host's (source, tool and version).
    pub facts: Vec<(String, String)>,
}

/// One function in two listings: instruction counts before and after
/// (`None` where it does not appear, for example inlined in release).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FunctionChange {
    pub name: String,
    pub before: Option<usize>,
    pub after: Option<usize>,
}

/// Makes listings of one language's source files.
pub trait ListingProvider: Send + Sync + fmt::Debug {
    /// Local id (`native`, `bytecode`).
    fn id(&self) -> &str;
    fn label(&self) -> &str;
    /// Listings a file of this name can have (none when not this
    /// provider's language).
    fn kinds(&self, file_name: &str) -> Vec<ListingKindInfo>;
    /// File names whose nearest copy the host reads for [`Self::plan`]
    /// (for example `Cargo.toml` for the edition). At most 4 are read.
    fn context_files(&self, _file_name: &str) -> Vec<String> {
        Vec::new()
    }
    /// Ways to make the listing, best first; the host runs the first
    /// whose tool it resolves. An error says why none applies.
    fn plan(&self, input: &ListingInput<'_>) -> Result<Vec<ListingPlan>, String>;
    /// Read the tool's output into an inspection with one document
    /// ([`LISTING_KEY`]).
    fn read(
        &self,
        request: &ListingRequest,
        output: ListingOutput,
        limits: &Limits,
    ) -> Result<(Inspection, VirtualDocument), ArtifactError>;
    /// Functions whose sizes differ between two listings of one kind.
    fn compare(
        &self,
        _kind: &str,
        _before: &str,
        _after: &str,
        _limit: usize,
    ) -> Vec<FunctionChange> {
        Vec::new()
    }
}
