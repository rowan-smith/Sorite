//! Providers compiled into the IDE.
//!
//! The generic workspace-root marker, the list of bundled providers, and
//! small helpers. Each language's providers live in its own module
//! (`rust`, `dotnet`, `python`); none of them runs a build tool,
//! interpreter or project script to discover anything.

use std::ffi::OsStr;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use super::{
    LanguageProvider, ProviderError, ProviderId, ProviderRole, RootMarker, SemanticConfig,
};
use crate::capability::{Capability, CapabilitySet};
use crate::lsp::ServerConfig;

/// Largest manifest file read to name a target.
const MAX_MANIFEST_READ: u64 = 256 * 1024;

pub fn bundled_providers() -> Vec<Arc<dyn LanguageProvider>> {
    vec![
        Arc::new(MarkerOnly::new(
            "axiom.generic/workspace-root",
            GENERIC_MARKERS,
        )),
        Arc::new(super::rust::CargoProjects::new()),
        Arc::new(super::rust::RustToolchain::new()),
        Arc::new(super::rust::CargoTasks::new()),
        Arc::new(super::rust::RustDebug::new()),
        Arc::new(super::rust_predict::RustPrediction::new()),
        Arc::new(Semantic::new(
            "axiom.rust/rust-analyzer",
            ServerConfig::rust_analyzer(),
        )),
        Arc::new(super::dotnet::DotnetProjects::new()),
        Arc::new(super::dotnet::DotnetToolchain::new()),
        Arc::new(super::dotnet::DotnetTasks::new()),
        Arc::new(super::dotnet::DotnetDebug::new()),
        Arc::new(super::csharp_predict::CSharpPrediction::new()),
        Arc::new(Semantic::new(
            "axiom.csharp/csharp-ls",
            ServerConfig::csharp_ls(),
        )),
        Arc::new(super::python::PythonProjects::new()),
        Arc::new(super::python::PythonToolchain::new()),
        Arc::new(super::python::PyrightSemantic::new()),
        Arc::new(super::python::PythonTasks::new()),
        Arc::new(super::python::PythonDebug::new()),
        Arc::new(super::python_predict::PythonPrediction::new()),
    ]
}

const GENERIC_MARKERS: &[RootMarker] = &[
    RootMarker::File(".git"),
    RootMarker::File("package.json"),
    RootMarker::File("tsconfig.json"),
    RootMarker::File("go.mod"),
];

fn id(text: &str) -> ProviderId {
    ProviderId::parse(text).expect("bundled provider ids are valid")
}

pub(crate) fn bundled_id(text: &str) -> ProviderId {
    id(text)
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

pub(crate) fn read_small_toml(path: &Path) -> Option<toml::Table> {
    let meta = std::fs::symlink_metadata(path).ok()?;
    if !meta.is_file() || meta.len() > MAX_MANIFEST_READ {
        return None;
    }
    std::fs::read_to_string(path).ok()?.parse().ok()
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

/// The newest `<stem>-<major>` program on `PATH` (for example
/// `lldb-dap-18`, as Debian and Ubuntu name versioned LLVM tools), when no
/// unversioned name exists.
pub fn find_versioned_on_path(stem: &str, path_var: Option<&OsStr>) -> Option<PathBuf> {
    let prefix = format!("{stem}-");
    let mut best: Option<(u32, PathBuf)> = None;
    for dir in std::env::split_paths(path_var?).filter(|dir| dir.is_absolute()) {
        let Ok(entries) = std::fs::read_dir(&dir) else {
            continue;
        };
        for entry in entries.flatten().take(10_000) {
            let name = entry.file_name().to_string_lossy().into_owned();
            let name = name
                .strip_suffix(std::env::consts::EXE_SUFFIX)
                .unwrap_or(&name)
                .to_owned();
            let Some(major) = name
                .strip_prefix(&prefix)
                .and_then(|v| v.parse::<u32>().ok())
            else {
                continue;
            };
            let path = entry.path();
            if path.is_file() && best.as_ref().is_none_or(|(m, _)| major > *m) {
                best = Some((major, path));
            }
        }
    }
    best.map(|(_, path)| path)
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
