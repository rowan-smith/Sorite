//! Listings (Phase 3 024 and 025), part of the `artifacts` subsystem.
//!
//! A listing is what a tool makes of one source file: assembly, LLVM IR
//! or Rust MIR from a compiler, or bytecode from Python's own compiler.
//! The language knowledge is in [`ListingProvider`]s (the built-in
//! compiler one, and those of the bundled language modules); the host
//! here only resolves, checks and runs. A listing opens like an
//! inspected artifact (one read-only document, symbols, source anchors),
//! so navigation, search and staleness work the same.
//!
//! Making one runs a tool, so it is an explicit request that needs the
//! workspace's `WorkspaceExecution` trust and a tool the toolchain service
//! resolves. The tool reads the source where it is, writes the listing to
//! its standard output, works in a private temporary folder and runs
//! under the subsystem's deadline, cancel token and output limit. Nothing
//! it compiles is executed.

use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Instant;

pub use ide_artifacts::{
    BuildProfile, FunctionChange, ListingInput, ListingKindInfo, ListingProvider, ListingRequest,
};

use crate::Ide;
use crate::artifacts::{ArtifactEntry, ArtifactId, DocumentView, INSPECT_ACCESS, MAX_DIFFERENCES};

/// Longest context file (`Cargo.toml`) read for a plan.
const MAX_CONTEXT: u64 = 256 * 1024;
/// At most this many context files are read.
const MAX_CONTEXT_FILES: usize = 4;
/// Longest source text given to a plan (larger files get none).
const MAX_PLAN_TEXT: u64 = 4 * 1024 * 1024;

/// A listing provider and the module that contributes it.
#[derive(Debug, Clone)]
pub(crate) struct ListingSource {
    pub(crate) module: String,
    pub(crate) provider: Arc<dyn ListingProvider>,
}

impl ListingSource {
    pub(crate) fn qualified(&self) -> String {
        format!("{}/{}", self.module, self.provider.id())
    }
}

/// A run the artifacts subsystem makes (resolved on the owner thread).
#[derive(Debug, Clone)]
pub(crate) struct Compile {
    pub(crate) request: ListingRequest,
    pub(crate) source: ListingSource,
    /// The tool id (`rustc`, `python`).
    pub(crate) tool: String,
    pub(crate) program: PathBuf,
    pub(crate) args: Vec<OsString>,
    pub(crate) env: Vec<(String, String)>,
    /// Environment prefixes the tool keeps.
    pub(crate) prefixes: Vec<String>,
    pub(crate) title: String,
    pub(crate) facts: Vec<(String, String)>,
    /// Who answers for the compiler's process tree: an agent session's
    /// listing (AG-014) runs contained under its supervisor.
    pub(crate) holder: ide_process::Holder,
}

/// A small file read without following links, or `None`.
fn read_small(path: &Path, max: u64) -> Option<String> {
    let meta = std::fs::symlink_metadata(path).ok()?;
    if !meta.is_file() || meta.len() > max {
        return None;
    }
    std::fs::read_to_string(path).ok()
}

/// The nearest copy of each named file in the source's folder or above
/// it, up to the folder root.
fn context_files(root: &Path, source: &Path, names: &[String]) -> Vec<(String, String)> {
    let mut out = Vec::new();
    for name in names.iter().take(MAX_CONTEXT_FILES) {
        if name.is_empty() || name.contains(['/', '\\']) || name == "." || name == ".." {
            continue;
        }
        let mut folder = source.parent();
        while let Some(dir) = folder.filter(|d| d.starts_with(root)) {
            if let Some(text) = read_small(&dir.join(name), MAX_CONTEXT) {
                out.push((name.clone(), text));
                break;
            }
            folder = dir.parent();
        }
    }
    out
}

impl Ide {
    /// The provider that makes listings of files named `file_name`.
    fn listing_source(&self, file_name: &str, kind: Option<&str>) -> Option<ListingSource> {
        self.artifacts
            .listing_sources()
            .iter()
            .find(|s| {
                s.provider
                    .kinds(file_name)
                    .iter()
                    .any(|k| kind.is_none_or(|kind| k.id == kind))
            })
            .cloned()
    }

    /// Listings `source` can have, by its language (none for other
    /// files). Whether the tool is installed is known only when the
    /// listing is made.
    pub fn listing_kinds(&self, source: &Path) -> Vec<ListingKindInfo> {
        let Some(name) = source.file_name().and_then(|n| n.to_str()) else {
            return Vec::new();
        };
        self.listing_source(name, None)
            .map(|s| s.provider.kinds(name))
            .unwrap_or_default()
    }

    /// Make the listing `request` asks for of `source` (a file inside an
    /// open folder) in the background. It opens as an artifact with one
    /// document; read it with [`Ide::artifact`]. Asking again for an open
    /// listing makes it again. Refused without `WorkspaceExecution` trust
    /// or a resolved tool.
    pub fn generate_listing(
        &mut self,
        source: &Path,
        request: ListingRequest,
    ) -> Result<ArtifactId, String> {
        self.generate_listing_held(source, request, ide_process::Holder::Person)
    }

    /// [`Ide::generate_listing`] for `holder` (an agent session, AG-014).
    pub(crate) fn generate_listing_held(
        &mut self,
        source: &Path,
        request: ListingRequest,
        holder: ide_process::Holder,
    ) -> Result<ArtifactId, String> {
        if holder != ide_process::Holder::Person {
            // It holds the text of every file that is included, also of
            // those outside the folders that an agent may read.
            if request.kind == ide_generated_code::PREPROCESSED {
                return Err("only a person can ask for the preprocessed source".into());
            }
            self.apply_agent_limits();
        }
        if source
            .components()
            .any(|c| matches!(c, std::path::Component::ParentDir))
        {
            return Err("the path must not contain `..`".into());
        }
        let (root, source) = self
            .owner_root_respelled(source)
            .map(|(w, p)| (w.root().to_path_buf(), p))
            .ok_or("the file is outside the open folders")?;
        self.check(
            &crate::access::user(),
            crate::access::Request::new(INSPECT_ACCESS).at(&source),
        )
        .map_err(|e| crate::access::reason(&e))?;
        let name = source
            .file_name()
            .and_then(|n| n.to_str())
            .ok_or("the file name is not valid text")?
            .to_owned();
        let provider = self
            .listing_source(&name, Some(&request.kind))
            .ok_or_else(|| match self.listing_source(&name, None) {
                Some(_) => format!("{name} has no `{}` listing", request.kind),
                None => format!("no installed language module makes listings of {name}"),
            })?;
        let text = read_small(&source, MAX_PLAN_TEXT).unwrap_or_default();
        let context = context_files(&root, &source, &provider.provider.context_files(&name));
        let plans = provider.provider.plan(&ListingInput {
            file_name: &name,
            request: &request,
            text: &text,
            context: &context,
        })?;
        if plans.is_empty() {
            return Err(format!("no tool makes this listing of {name}"));
        }
        self.authorize_in(crate::trust::Permission::WorkspaceExecution, &source)
            .map_err(|why| {
                format!(
                    "making a listing runs {}, which this workspace may not do yet: {why}",
                    plans[0].tool
                )
            })?;
        let mut missing = Vec::new();
        let mut found = None;
        for plan in plans {
            match self.resolve_service_tool(
                &plan.tool,
                ide_toolchains::requirements::Constraint::Any,
                "listing",
            ) {
                Ok((installation, env)) => {
                    found = Some((plan, installation, env));
                    break;
                }
                Err(why) => missing.push(format!("{}: {why}", plan.tool)),
            }
        }
        let (plan, installation, env) = found.ok_or_else(|| {
            format!(
                "no tool for this listing was found.\n\n{}",
                missing.join("\n\n")
            )
        })?;
        let args = plan
            .args
            .iter()
            .map(|a| match a {
                ide_artifacts::ToolArg::Text(t) => OsString::from(t),
                ide_artifacts::ToolArg::Input => source.clone().into_os_string(),
            })
            .collect();
        let kind_label = provider
            .provider
            .kinds(&name)
            .into_iter()
            .find(|k| k.id == request.kind)
            .map_or_else(|| request.kind.clone(), |k| k.label);
        let mut facts = vec![("Source".to_owned(), name.clone())];
        facts.extend(plan.facts);
        facts.push((
            "Tool".to_owned(),
            match &installation.version {
                Some(v) => format!("{} {v}", plan.tool),
                None => plan.tool.clone(),
            },
        ));
        let compile = Compile {
            title: format!("{name} ({kind_label})"),
            request,
            source: provider,
            tool: plan.tool,
            program: installation.executable,
            args,
            env,
            prefixes: plan.env_prefixes,
            facts,
            holder,
        };
        let parts = self.parts(Instant::now());
        let (mut cx, artifacts) = (parts.cx, parts.artifacts);
        let id = artifacts.open_listing(&mut cx, root, source, compile)?;
        if artifacts.entry(id).is_some_and(ArtifactEntry::busy) {
            self.notify_artifact(id);
        }
        Ok(id)
    }

    /// Functions whose sizes differ between two listings of the same kind
    /// (for example debug and release): `None` where a function is absent
    /// (inlined or removed).
    pub fn compare_listings(
        &self,
        before: ArtifactId,
        after: ArtifactId,
    ) -> Result<Vec<FunctionChange>, String> {
        let get = |id| -> Result<(String, &ListingRequest, &str), String> {
            let entry: &ArtifactEntry = self.artifacts.entry(id).ok_or("no such listing")?;
            let request = entry
                .listing
                .as_ref()
                .ok_or("only listings can be compared this way")?;
            match entry.document(ide_artifacts::LISTING_KEY) {
                Some(DocumentView::Ready(document)) => Ok((
                    entry
                        .path
                        .file_name()
                        .map(|n| n.to_string_lossy().into_owned())
                        .unwrap_or_default(),
                    request,
                    document.text.as_str(),
                )),
                _ => Err("both listings must be made first".into()),
            }
        };
        let (name, kind, old) = get(before)?;
        let (_, other, new) = get(after)?;
        if kind.kind != other.kind {
            return Err("compare two listings of the same kind".into());
        }
        let provider = self
            .listing_source(&name, Some(&kind.kind))
            .ok_or("the listing's language module is no longer installed")?;
        Ok(provider
            .provider
            .compare(&kind.kind, old, new, MAX_DIFFERENCES))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn context_files_are_the_nearest_inside_the_root() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("w");
        std::fs::create_dir_all(root.join("app/src")).unwrap();
        std::fs::write(dir.path().join("Cargo.toml"), "outside").unwrap();
        std::fs::write(root.join("Cargo.toml"), "top").unwrap();
        std::fs::write(root.join("app/Cargo.toml"), "near").unwrap();
        let names = ["Cargo.toml".to_owned(), "../x".to_owned()];
        assert_eq!(
            context_files(&root, &root.join("app/src/main.rs"), &names),
            [("Cargo.toml".to_owned(), "near".to_owned())]
        );
        std::fs::remove_file(root.join("Cargo.toml")).unwrap();
        assert!(context_files(&root, &root.join("loose.rs"), &names).is_empty());
    }
}
