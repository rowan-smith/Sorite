//! Providers compiled into the IDE.
//!
//! These read file names and small manifest files only. They never run a
//! build tool, interpreter or project script. Fuller metadata, toolchain
//! versions, tasks and debugging arrive with the Rust, .NET and Python
//! integrations (tasks 012 to 015).

use std::collections::BTreeMap;
use std::ffi::OsStr;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use super::{
    CancelToken, LanguageProvider, ProjectDescriptor, ProjectTarget, ProviderError, ProviderId,
    ProviderRole, RootMarker, SemanticConfig, TargetKind, ToolchainRequest, ToolchainStatus,
    WorkspaceSnapshot,
};
use crate::capability::{Capability, CapabilitySet};
use crate::language::LanguageId;
use crate::lsp::ServerConfig;

/// Largest manifest file read to name a target.
const MAX_MANIFEST_READ: u64 = 256 * 1024;

pub fn bundled_providers() -> Vec<Arc<dyn LanguageProvider>> {
    vec![
        Arc::new(MarkerOnly::new(
            "axiom.generic/workspace-root",
            GENERIC_MARKERS,
        )),
        Arc::new(Projects::new(
            "axiom.rust/project",
            "rust",
            RUST_MARKERS,
            rust_target,
        )),
        Arc::new(Toolchain::new(
            "axiom.rust/toolchain",
            &["cargo"],
            "Install Rust with rustup (https://rustup.rs), then reopen the workspace.",
        )),
        Arc::new(Semantic::new(
            "axiom.rust/rust-analyzer",
            ServerConfig::rust_analyzer(),
        )),
        Arc::new(Projects::new(
            "axiom.csharp/project",
            "csharp",
            CSHARP_MARKERS,
            csharp_target,
        )),
        Arc::new(Toolchain::new(
            "axiom.csharp/toolchain",
            &["dotnet"],
            "Install the .NET SDK (https://dotnet.microsoft.com/download), then reopen the workspace.",
        )),
        Arc::new(Projects::new(
            "axiom.python/project",
            "python",
            PYTHON_MARKERS,
            python_target,
        )),
        Arc::new(Toolchain::new(
            "axiom.python/toolchain",
            &["python3", "python"],
            "Install Python 3 (https://www.python.org/downloads/) or select an interpreter, then reopen the workspace.",
        )),
    ]
}

const GENERIC_MARKERS: &[RootMarker] = &[
    RootMarker::File(".git"),
    RootMarker::File("package.json"),
    RootMarker::File("tsconfig.json"),
    RootMarker::File("go.mod"),
];
const RUST_MARKERS: &[RootMarker] = &[RootMarker::File("Cargo.toml")];
const CSHARP_MARKERS: &[RootMarker] = &[
    RootMarker::Suffix(".sln"),
    RootMarker::Suffix(".slnx"),
    RootMarker::Suffix(".csproj"),
];
const PYTHON_MARKERS: &[RootMarker] = &[
    RootMarker::File("pyproject.toml"),
    RootMarker::File("setup.py"),
    RootMarker::File("setup.cfg"),
];

fn id(text: &str) -> ProviderId {
    ProviderId::parse(text).expect("bundled provider ids are valid")
}

/// Contributes root markers only (no projects).
#[derive(Debug)]
struct MarkerOnly {
    id: ProviderId,
    markers: &'static [RootMarker],
}

impl MarkerOnly {
    fn new(text: &str, markers: &'static [RootMarker]) -> Self {
        Self {
            id: id(text),
            markers,
        }
    }
}

impl LanguageProvider for MarkerOnly {
    fn id(&self) -> &ProviderId {
        &self.id
    }
    fn roles(&self) -> &[ProviderRole] {
        &[]
    }
    fn root_markers(&self) -> &[RootMarker] {
        self.markers
    }
}

type TargetFn = fn(&Path, &str) -> Option<ProjectTarget>;

/// Finds projects by marker files in a snapshot; one project per folder.
#[derive(Debug)]
struct Projects {
    id: ProviderId,
    language: LanguageId,
    markers: &'static [RootMarker],
    target: TargetFn,
}

impl Projects {
    fn new(text: &str, language: &str, markers: &'static [RootMarker], target: TargetFn) -> Self {
        Self {
            id: id(text),
            language: LanguageId::new(language),
            markers,
            target,
        }
    }
}

impl LanguageProvider for Projects {
    fn id(&self) -> &ProviderId {
        &self.id
    }
    fn roles(&self) -> &[ProviderRole] {
        &[ProviderRole::Project]
    }
    fn root_markers(&self) -> &[RootMarker] {
        self.markers
    }
    fn discover_projects(
        &self,
        snapshot: &WorkspaceSnapshot,
        cancel: &CancelToken,
    ) -> Result<Vec<ProjectDescriptor>, ProviderError> {
        let mut by_folder: BTreeMap<&str, Vec<ProjectTarget>> = BTreeMap::new();
        for entry in snapshot.files() {
            cancel.check()?;
            if self.markers.iter().any(|m| m.matches(entry.file_name())) {
                let targets = by_folder.entry(entry.folder()).or_default();
                if let Some(target) =
                    (self.target)(&snapshot.absolute(&entry.path), entry.file_name())
                {
                    targets.push(target);
                }
            }
        }
        Ok(by_folder
            .into_iter()
            .map(|(folder, mut targets)| {
                targets.sort_by(|a, b| a.name.cmp(&b.name));
                targets.dedup();
                ProjectDescriptor {
                    id: format!(
                        "{}#{}",
                        self.id,
                        if folder.is_empty() { "." } else { folder }
                    ),
                    provider: self.id.clone(),
                    root: snapshot.absolute(folder),
                    language: self.language.clone(),
                    targets,
                }
            })
            .collect())
    }
}

fn read_small_toml(path: &Path) -> Option<toml::Table> {
    let meta = std::fs::symlink_metadata(path).ok()?;
    if !meta.is_file() || meta.len() > MAX_MANIFEST_READ {
        return None;
    }
    std::fs::read_to_string(path).ok()?.parse().ok()
}

fn package_target(table: &toml::Table, section: &str) -> Option<ProjectTarget> {
    let name = table.get(section)?.get("name")?.as_str()?;
    Some(ProjectTarget {
        name: name.to_owned(),
        kind: TargetKind::Package,
    })
}

fn rust_target(path: &Path, _file: &str) -> Option<ProjectTarget> {
    package_target(&read_small_toml(path)?, "package")
}

fn python_target(path: &Path, file: &str) -> Option<ProjectTarget> {
    (file == "pyproject.toml")
        .then(|| read_small_toml(path))
        .flatten()
        .and_then(|t| package_target(&t, "project"))
}

fn csharp_target(_path: &Path, file: &str) -> Option<ProjectTarget> {
    let (stem, kind) = if let Some(stem) = file.strip_suffix(".csproj") {
        (stem, TargetKind::Package)
    } else {
        let stem = file
            .strip_suffix(".slnx")
            .or_else(|| file.strip_suffix(".sln"))?;
        (stem, TargetKind::Solution)
    };
    Some(ProjectTarget {
        name: stem.to_owned(),
        kind,
    })
}

/// Looks for a program on `PATH` without running it.
#[derive(Debug)]
struct Toolchain {
    id: ProviderId,
    programs: &'static [&'static str],
    guidance: &'static str,
}

impl Toolchain {
    fn new(text: &str, programs: &'static [&'static str], guidance: &'static str) -> Self {
        Self {
            id: id(text),
            programs,
            guidance,
        }
    }
}

impl LanguageProvider for Toolchain {
    fn id(&self) -> &ProviderId {
        &self.id
    }
    fn roles(&self) -> &[ProviderRole] {
        &[ProviderRole::Toolchain]
    }
    fn discover_toolchain(
        &self,
        request: &ToolchainRequest,
        cancel: &CancelToken,
    ) -> Result<ToolchainStatus, ProviderError> {
        for program in self.programs {
            cancel.check()?;
            if let Some(path) = find_on_path(program, request.path_var.as_deref()) {
                return Ok(ToolchainStatus::Found {
                    name: (*program).to_owned(),
                    path,
                    version: None,
                });
            }
        }
        Ok(ToolchainStatus::Missing {
            name: self.programs[0].to_owned(),
            guidance: self.guidance.to_owned(),
        })
    }
}

/// Find `program` in the absolute entries of a `PATH` value. Relative
/// entries are ignored so a workspace folder can never supply the program.
pub fn find_on_path(program: &str, path_var: Option<&OsStr>) -> Option<PathBuf> {
    let file = format!("{program}{}", std::env::consts::EXE_SUFFIX);
    std::env::split_paths(path_var?)
        .filter(|dir| dir.is_absolute())
        .map(|dir| dir.join(&file))
        .find(|candidate| candidate.is_file())
}

/// Names the language server for a language.
#[derive(Debug)]
struct Semantic {
    id: ProviderId,
    server: ServerConfig,
}

impl Semantic {
    fn new(text: &str, server: ServerConfig) -> Self {
        Self {
            id: id(text),
            server,
        }
    }
}

impl LanguageProvider for Semantic {
    fn id(&self) -> &ProviderId {
        &self.id
    }
    fn roles(&self) -> &[ProviderRole] {
        &[ProviderRole::Semantic]
    }
    fn semantic(&self) -> Result<SemanticConfig, ProviderError> {
        Ok(SemanticConfig {
            server: self.server.clone(),
            // What the LSP client implements today.
            capabilities: CapabilitySet::empty()
                .with(Capability::Diagnostics)
                .with(Capability::Definition),
        })
    }
}
