//! What a project provider knows about one project's structure, for the
//! logical project model (P4-007, ADR 0103).
//!
//! A provider fills [`ProjectFacts`] for each [`crate::provider::ProjectDescriptor`]
//! it discovers. The core assembles the workspace model from these facts
//! alone: it holds no ecosystem rule about what a solution, a Cargo
//! workspace or a Gradle build is. Everything here is data; ecosystem
//! detail the shared model has no field for travels as namespaced
//! [`ProjectFacts::metadata`].
//!
//! Facts are **static** (read from files as written) unless a supervised
//! evaluation the person allowed produced them; [`FactOrigin`] records
//! which, and how.

use std::path::{Path, PathBuf};

/// Source sets kept per project; more are dropped and reported.
pub const MAX_SOURCE_SETS: usize = 512;
/// Exclusions kept per project.
pub const MAX_EXCLUSIONS: usize = 256;
/// References kept per project.
pub const MAX_REFERENCES: usize = 256;
/// Build configurations kept per project.
pub const MAX_CONFIGURATIONS: usize = 32;
/// Metadata entries kept per project.
pub const MAX_METADATA: usize = 32;
/// Variants kept per project (a solution of 64 projects with four
/// target frameworks each).
pub const MAX_VARIANTS: usize = 256;
/// Longest metadata key or value, in bytes.
pub const MAX_METADATA_TEXT: usize = 256;

/// A group of projects built together: a .NET solution, a Cargo
/// workspace, a Gradle build, a Maven reactor, a package workspace.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub struct ProjectGroup {
    pub kind: GroupKind,
    /// Shown name (the solution's or the workspace's).
    pub name: String,
    /// The file that defines the group (absolute), or its folder when the
    /// ecosystem has no such file. Two projects naming the same file are
    /// in the same group.
    pub file: PathBuf,
}

/// What kind of group. The model treats every kind alike; the kind is for
/// labels, icons (`project.group.*`) and filters.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum GroupKind {
    Solution,
    CargoWorkspace,
    GradleBuild,
    MavenReactor,
    PackageWorkspace,
    CMakeProject,
    MesonProject,
    Other,
}

impl GroupKind {
    /// The classification key suffix (`project.group.<key>`, ADR 0065).
    pub fn key(self) -> &'static str {
        match self {
            GroupKind::Solution => "solution",
            GroupKind::CargoWorkspace => "cargo-workspace",
            GroupKind::GradleBuild => "gradle-build",
            GroupKind::MavenReactor => "maven-reactor",
            GroupKind::PackageWorkspace => "package-workspace",
            GroupKind::CMakeProject => "cmake-project",
            GroupKind::MesonProject => "meson-project",
            GroupKind::Other => "other",
        }
    }
}

/// The role of a folder of a project.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Default)]
pub enum SourceSetKind {
    #[default]
    Main,
    Test,
    /// Written by the build (annotation processors, source generators,
    /// `OUT_DIR`, `obj/`, `dist/`). Never edited by refactorings.
    Generated,
    Resources,
}

impl SourceSetKind {
    /// The classification key suffix (`folder-role.<key>`, ADR 0065).
    pub fn key(self) -> &'static str {
        match self {
            SourceSetKind::Main => "source",
            SourceSetKind::Test => "test",
            SourceSetKind::Generated => "generated",
            SourceSetKind::Resources => "resources",
        }
    }
}

/// A folder (or single file) holding a project's sources of one kind.
/// A path outside the project's root is shared or linked source: the file
/// then belongs to every project that lists it.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub struct SourceSet {
    pub kind: SourceSetKind,
    /// Absolute.
    pub path: PathBuf,
    /// The target it builds into, when the ecosystem says.
    pub target: Option<String>,
}

/// A reference from one project to another.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub struct ProjectReference {
    pub kind: ReferenceKind,
    /// The referenced project's root folder or project file (absolute).
    /// The core matches it against discovered projects; a reference that
    /// matches none is kept as unresolved, never guessed.
    pub path: PathBuf,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum ReferenceKind {
    /// A project reference (`ProjectReference`, a path dependency, a
    /// workspace member dependency, a Gradle `project(...)`).
    Project,
    /// A target in another project built first (CMake `add_dependencies`).
    Build,
}

/// How the facts were obtained.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub enum FactOrigin {
    /// Read from files as written; nothing executed.
    #[default]
    Static,
    /// Read statically, but the file says things only the build can
    /// answer (conditions, computed properties); [`ProjectFacts::unresolved`]
    /// says which.
    Partial,
    /// From a supervised evaluation the person allowed (execution
    /// permission). Never produced by opening a folder.
    Evaluated(Evaluation),
}

impl FactOrigin {
    pub fn is_evaluated(&self) -> bool {
        matches!(self, FactOrigin::Evaluated(_))
    }

    pub fn label(&self) -> &'static str {
        match self {
            FactOrigin::Static => "static",
            FactOrigin::Partial => "partial",
            FactOrigin::Evaluated(_) => "evaluated",
        }
    }
}

/// How an evaluation ran: the tool, its version when known, and the
/// command as shown to the person.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Evaluation {
    pub tool: String,
    pub version: Option<String>,
    pub command: String,
}

/// One target framework or build variant with its own resolved facts
/// (a multi-targeted .NET project has one per framework).
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Default)]
pub struct Variant {
    /// `net8.0`, a Cargo feature set, a CMake configuration.
    pub name: String,
    /// The target it belongs to, when the project builds several (a
    /// solution folder's project files).
    pub target: Option<String>,
    /// Project references of this variant only (absolute paths).
    pub references: Vec<PathBuf>,
    /// Package dependencies of this variant, as `name` or `name@version`.
    pub packages: Vec<String>,
    /// Defines or cfg values of this variant.
    pub defines: Vec<String>,
}

/// What a provider knows about one project's structure.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct ProjectFacts {
    /// The group this project belongs to, if any.
    pub group: Option<ProjectGroup>,
    /// Source folders by role. Empty means "the project root is main
    /// source" (the core applies that default).
    pub source_sets: Vec<SourceSet>,
    /// Folders inside the root that are not the project's (nested
    /// projects are excluded by the core already; build output, vendored
    /// trees). Absolute.
    pub exclusions: Vec<PathBuf>,
    pub references: Vec<ProjectReference>,
    /// Build configurations or profiles the person can choose
    /// (`Debug`, `Release`, `dev`, CMake presets).
    pub configurations: Vec<String>,
    /// Per-variant resolved facts (evaluated models; empty otherwise).
    pub variants: Vec<Variant>,
    pub origin: FactOrigin,
    /// Facts the static reading could not answer, shown rather than
    /// guessed.
    pub unresolved: Vec<String>,
    /// Ecosystem detail, as `ecosystem.key` = value (`rust.edition`,
    /// `dotnet.sdk`, `java.release`).
    pub metadata: Vec<(String, String)>,
}

impl ProjectFacts {
    /// Clamp every list to its bound and drop entries that are not
    /// absolute paths, returning a note per thing dropped. The core calls
    /// this on every contribution, so a misbehaving provider cannot grow
    /// the model without limit.
    pub fn bounded(mut self) -> (Self, Vec<String>) {
        let mut notes = Vec::new();
        let mut clamp = |len: usize, max: usize, what: &str| {
            if len > max {
                notes.push(format!("{} {what} beyond {max} were dropped", len - max));
            }
        };
        self.source_sets.retain(|s| s.path.is_absolute());
        self.exclusions.retain(|p| p.is_absolute());
        self.references.retain(|r| r.path.is_absolute());
        // Paths are compared by their components, so `a/../b` is
        // written as `b`.
        for s in &mut self.source_sets {
            s.path = normalize(&s.path);
        }
        for p in &mut self.exclusions {
            *p = normalize(p);
        }
        for r in &mut self.references {
            r.path = normalize(&r.path);
        }
        if let Some(g) = &mut self.group {
            g.file = normalize(&g.file);
        }
        clamp(self.source_sets.len(), MAX_SOURCE_SETS, "source sets");
        clamp(self.exclusions.len(), MAX_EXCLUSIONS, "exclusions");
        clamp(self.references.len(), MAX_REFERENCES, "references");
        clamp(
            self.configurations.len(),
            MAX_CONFIGURATIONS,
            "configurations",
        );
        clamp(self.metadata.len(), MAX_METADATA, "metadata entries");
        clamp(self.variants.len(), MAX_VARIANTS, "variants");
        self.source_sets.truncate(MAX_SOURCE_SETS);
        self.exclusions.truncate(MAX_EXCLUSIONS);
        self.references.truncate(MAX_REFERENCES);
        self.configurations.truncate(MAX_CONFIGURATIONS);
        self.variants.truncate(MAX_VARIANTS);
        for v in &mut self.variants {
            v.references.retain(|p| p.is_absolute());
            for p in &mut v.references {
                *p = normalize(p);
            }
            v.references.truncate(MAX_REFERENCES);
            v.packages.truncate(MAX_REFERENCES);
            v.defines.truncate(MAX_REFERENCES);
            truncate_text(&mut v.name);
        }
        self.metadata.truncate(MAX_METADATA);
        for (k, v) in &mut self.metadata {
            truncate_text(k);
            truncate_text(v);
        }
        self.unresolved.truncate(MAX_METADATA);
        for u in &mut self.unresolved {
            truncate_text(u);
        }
        if let Some(group) = &self.group
            && !group.file.is_absolute()
        {
            notes.push("a group with a relative file was dropped".into());
            self.group = None;
        }
        (self, notes)
    }

    /// The target whose source set holds `file`, the innermost one.
    pub fn target_of(&self, file: &Path) -> Option<&str> {
        self.source_sets
            .iter()
            .filter(|s| file.starts_with(&s.path))
            .max_by_key(|s| s.path.components().count())?
            .target
            .as_deref()
    }

    /// The value of metadata `key`.
    pub fn meta(&self, key: &str) -> Option<&str> {
        self.metadata
            .iter()
            .find(|(k, _)| k == key)
            .map(|(_, v)| v.as_str())
    }

    /// Add a source set if the folder exists (providers call this while
    /// reading conventional layouts).
    pub fn add_source_set_if_dir(&mut self, kind: SourceSetKind, path: &Path) {
        if path.is_dir() && !self.source_sets.iter().any(|s| s.path == path) {
            self.source_sets.push(SourceSet {
                kind,
                path: path.to_path_buf(),
                target: None,
            });
        }
    }

    /// Add a project reference unless already present.
    pub fn add_reference(&mut self, kind: ReferenceKind, path: PathBuf) {
        let reference = ProjectReference { kind, path };
        if !self.references.contains(&reference) {
            self.references.push(reference);
        }
    }
}

/// `path` with `.` dropped and `..` applied to the components before
/// it, without touching the file system (links are not resolved).
pub fn normalize(path: &Path) -> PathBuf {
    use std::path::Component;
    let mut out = PathBuf::new();
    for c in path.components() {
        match c {
            Component::CurDir => {}
            Component::ParentDir => {
                if !matches!(
                    out.components().next_back(),
                    None | Some(Component::RootDir | Component::Prefix(_))
                ) {
                    out.pop();
                }
            }
            other => out.push(other.as_os_str()),
        }
    }
    out
}

// ---- evaluated models ------------------------------------------------------------

/// The metadata key under which an evaluation reports the toolchain that
/// answered, as the tool itself names it (contract 3.38). The host compares
/// it with the project's: equal means the choice is confirmed.
pub const REPORTED_TOOLCHAIN: &str = "toolchain.reported";

/// Version of the evaluation exchange between the host and a provider
/// ([`crate::provider::LanguageProvider::evaluation_step`]).
pub const EVALUATION_VERSION: u32 = 1;
/// Steps one evaluation may take; more is a provider error.
pub const MAX_EVALUATION_STEPS: usize = 64;
/// Output kept per step, in bytes.
pub const MAX_EVALUATION_OUTPUT: usize = 16 * 1024 * 1024;
/// Input files an evaluated model may name for its freshness check.
pub const MAX_EVALUATION_INPUTS: usize = 256;

/// One supervised command of an evaluation: run in a trusted folder,
/// without input, with a time limit; standard output is captured.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EvaluationStep {
    pub invocation: crate::provider::Invocation,
    /// What it does, for progress and errors (`cargo metadata`).
    pub label: String,
}

/// What one step printed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EvaluationOutput {
    pub label: String,
    pub success: bool,
    /// How it ended (`exit status 0`).
    pub status: String,
    pub stdout: String,
    pub stderr_tail: Vec<String>,
}

/// A provider's evaluated model of one project.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EvaluatedModel {
    /// The facts, with [`FactOrigin::Evaluated`].
    pub facts: ProjectFacts,
    /// Files the evaluation read (manifests, imports, property files),
    /// absolute. The host stamps them: when one changes, the model is
    /// stale until evaluated again.
    pub inputs: Vec<PathBuf>,
}

fn truncate_text(text: &mut String) {
    if text.len() > MAX_METADATA_TEXT {
        let mut end = MAX_METADATA_TEXT;
        while !text.is_char_boundary(end) {
            end -= 1;
        }
        text.truncate(end);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bounded_clamps_lists_and_drops_relative_paths() {
        let root = std::env::temp_dir();
        let mut facts = ProjectFacts::default();
        for i in 0..(MAX_SOURCE_SETS + 5) {
            facts.source_sets.push(SourceSet {
                kind: SourceSetKind::Main,
                path: root.join(format!("s{i}")),
                target: None,
            });
        }
        facts.source_sets.push(SourceSet {
            kind: SourceSetKind::Test,
            path: PathBuf::from("relative"),
            target: None,
        });
        facts
            .metadata
            .push(("k".into(), "é".repeat(MAX_METADATA_TEXT)));
        facts.group = Some(ProjectGroup {
            kind: GroupKind::Solution,
            name: "s".into(),
            file: PathBuf::from("a.sln"),
        });
        let (facts, notes) = facts.bounded();
        assert_eq!(facts.source_sets.len(), MAX_SOURCE_SETS);
        assert!(facts.source_sets.iter().all(|s| s.path.is_absolute()));
        assert!(facts.metadata[0].1.len() <= MAX_METADATA_TEXT);
        assert!(facts.group.is_none());
        assert_eq!(notes.len(), 2, "{notes:?}");
    }

    #[test]
    fn normalize_applies_parent_components_lexically() {
        let base = std::env::temp_dir();
        assert_eq!(normalize(&base.join("a/../b/./c")), base.join("b/c"));
        assert_eq!(normalize(&base.join("a/b/../../x")), base.join("x"));
    }

    #[test]
    fn keys_are_stable() {
        assert_eq!(GroupKind::Solution.key(), "solution");
        assert_eq!(SourceSetKind::Generated.key(), "generated");
        assert_eq!(SourceSetKind::Main.key(), "source");
    }
}
