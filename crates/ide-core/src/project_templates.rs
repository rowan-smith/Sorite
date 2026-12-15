//! New projects from templates (Phase 3 035).
//!
//! Template providers are admitted through the project template contract
//! (`sorite.project.templates`, ADR 0051); each ecosystem crate registers
//! its own, and a generic "Empty project" is always there. Creating a
//! project is the person's own act, from the welcome page or the File
//! menu:
//!
//! - the person picks the parent folder and the name; the new folder must
//!   not exist yet, so nothing is ever overwritten or merged;
//! - the provider only describes files; the scaffold is checked (relative
//!   paths that stay inside, bounded counts and sizes) before anything is
//!   written;
//! - files go into a hidden temporary folder beside the target, which is
//!   renamed into place at the end, so a failure leaves nothing half made;
//! - nothing runs: no build tool, package manager or script. The new
//!   folder opens untrusted like any other.

use std::path::{Path, PathBuf};

use ide_languages::project_templates::{ListedTemplate, Refusal, Registration, Registry};

use crate::Ide;
use crate::invalidations::Invalidation;
use crate::subsystem::{Cx, Subsystem};

/// The subsystem: the admitted template providers.
pub(crate) struct ProjectTemplatesState {
    registry: Registry,
}

impl ProjectTemplatesState {
    pub(crate) fn new() -> Self {
        let mut registry = Registry::default();
        for registration in ide_languages::provider::bundled_template_providers() {
            registry.register(registration);
        }
        Self { registry }
    }
}

impl Subsystem for ProjectTemplatesState {
    fn poll(&mut self, _cx: &mut Cx<'_>) {}
}

/// A project that was made.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CreatedProject {
    /// The new folder.
    pub path: PathBuf,
    /// The file the template shows first.
    pub open: Option<PathBuf>,
}

/// Removes a temporary folder unless it was renamed into place.
struct Staging(Option<PathBuf>);

impl Drop for Staging {
    fn drop(&mut self) {
        if let Some(dir) = self.0.take() {
            let _ = std::fs::remove_dir_all(dir);
        }
    }
}

impl Ide {
    /// Every template, for the "New project" list.
    pub fn project_templates(&self) -> Vec<ListedTemplate> {
        self.scaffolds.registry.templates()
    }

    /// Template providers that were not admitted, and why.
    pub fn project_template_refusals(&self) -> &[Refusal] {
        self.scaffolds.registry.refused()
    }

    /// Admit a template provider (an extension's, or a test's).
    pub fn register_project_template_provider(&mut self, registration: Registration) -> bool {
        let added = self.scaffolds.registry.register(registration);
        if added {
            self.mark(Invalidation::Registry {
                registry: crate::contracts::RegistryKind::Providers,
            });
        }
        added
    }

    /// Make a new project `name` in `parent` from template `template`
    /// (`provider#template`). The folder `parent/name` must not exist.
    /// Nothing runs; open the result with [`Ide::open_workspace`].
    pub fn create_project(
        &mut self,
        template: &str,
        name: &str,
        parent: &Path,
    ) -> Result<CreatedProject, String> {
        let scaffold = self.scaffolds.registry.scaffold(template, name)?;
        if !parent.is_absolute() {
            return Err("choose a folder to put the project in".into());
        }
        let parent = crate::workspace::canonicalize(parent)
            .map_err(|e| format!("{}: {e}", parent.display()))?;
        if !parent.is_dir() {
            return Err(format!("{} is not a folder", parent.display()));
        }
        let target = parent.join(name);
        match std::fs::symlink_metadata(&target) {
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
            Ok(_) => {
                return Err(format!(
                    "{} already exists; choose another name",
                    target.display()
                ));
            }
            Err(e) => return Err(format!("{}: {e}", target.display())),
        }
        let nonce = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| d.subsec_nanos());
        let staging_dir = parent.join(format!(".{name}.sorite-new-{}-{nonce}", std::process::id()));
        std::fs::create_dir(&staging_dir)
            .map_err(|e| format!("could not create the project in {}: {e}", parent.display()))?;
        let mut staging = Staging(Some(staging_dir.clone()));
        for file in &scaffold.files {
            let path = file
                .path
                .split('/')
                .fold(staging_dir.clone(), |p, part| p.join(part));
            if let Some(dir) = path.parent() {
                std::fs::create_dir_all(dir)
                    .map_err(|e| format!("could not create {}: {e}", file.path))?;
            }
            use std::io::Write;
            std::fs::OpenOptions::new()
                .write(true)
                .create_new(true)
                .open(&path)
                .and_then(|mut f| f.write_all(file.text.as_bytes()))
                .map_err(|e| format!("could not write {}: {e}", file.path))?;
        }
        // Another program may have made the folder meanwhile: a rename
        // onto an existing folder fails (or would replace an empty one on
        // Unix), so look once more just before.
        if std::fs::symlink_metadata(&target).is_ok() {
            return Err(format!(
                "{} appeared meanwhile; choose another name",
                target.display()
            ));
        }
        std::fs::rename(&staging_dir, &target)
            .map_err(|e| format!("could not create {}: {e}", target.display()))?;
        staging.0 = None;
        log::info!("created project {} from {template}", target.display());
        Ok(CreatedProject {
            open: scaffold
                .open
                .as_ref()
                .map(|o| o.split('/').fold(target.clone(), |p, part| p.join(part))),
            path: target,
        })
    }
}
