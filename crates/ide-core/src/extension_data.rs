//! Schemas and run configuration templates from extension manifests
//! (P4-035): which files a schema serves, and what Add Configuration
//! offers.
//!
//! A schema file is read when a file it names is open, as the package
//! listed it. A template only fills the form of a configuration: the
//! person saves it, and running it then follows the usual trust and
//! execution rules.

use std::path::{Path, PathBuf};

use ide_extensions::package::{self, Contents};
use ide_extensions::project_data::{
    MAX_SCHEMA_FILE, RunTemplateContribution, RunTemplateKind, SchemaSource,
};
use ide_extensions::{ActiveContributions, ExtensionSource, Manifest};
use ide_schemas::{ContributedSchema, SchemaRef};

use crate::runconfig::{self, EnvEntry, RunConfiguration, RunKind, Scope, relative_inside};
use crate::{Ide, Notice};

/// A run configuration an enabled extension offers to start from.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RunTemplate {
    pub extension: String,
    /// Its id is the template's, not yet one of the workspace's.
    pub config: RunConfiguration,
}

/// The configuration `t` starts from, or why it cannot be one.
fn configuration(t: &RunTemplateContribution) -> Result<RunConfiguration, String> {
    let kind = match t.kind {
        RunTemplateKind::Launch => RunKind::Launch,
        RunTemplateKind::Custom => RunKind::Custom,
    };
    let mut config = RunConfiguration::new(&t.id, &t.title, kind);
    config.description.clone_from(&t.description);
    config.program = Some(t.program.clone());
    config.args.clone_from(&t.args);
    config.cwd.clone_from(&t.cwd);
    config.toolchain.clone_from(&t.toolchain);
    config.env = t
        .env
        .iter()
        .map(|e| match (&e.value, &e.secret) {
            (_, Some(secret)) => EnvEntry::secret(&e.name, secret),
            (value, None) => EnvEntry::text(&e.name, value.clone().unwrap_or_default()),
        })
        .collect();
    if relative_inside(&t.program).is_none() {
        return Err(format!(
            "the program `{}` must be a name on PATH or a path inside the folder",
            t.program
        ));
    }
    // As strict as a file shared with a project: a warning there (a
    // password written as a value) is no start for anyone.
    match runconfig::check(&config, Scope::Shared).into_iter().next() {
        Some(issue) => Err(issue.message),
        None => Ok(config),
    }
}

/// The schema in `path` of the extension installed at `folder`. A file
/// the package listed must still be that file.
pub(crate) fn read_schema(folder: &Path, path: &str) -> Result<serde_json::Value, String> {
    let bytes = crate::icon_packs::read_in(folder, path, MAX_SCHEMA_FILE)?;
    if let Some(listed) = package::listed_digests(folder) {
        let wanted = listed
            .get(path)
            .and_then(|d| crate::icon_packs::parse_digest(d));
        if wanted != Some(crate::icon_packs::sha256(&bytes)) {
            return Err(format!("{path} is not the file the package came with"));
        }
    }
    parse_schema(path, &bytes)
}

fn parse_schema(path: &str, bytes: &[u8]) -> Result<serde_json::Value, String> {
    let value: serde_json::Value =
        serde_json::from_slice(bytes).map_err(|e| format!("{path} is not JSON: {e}"))?;
    if value.is_object() {
        Ok(value)
    } else {
        Err(format!("{path} is not a schema: it is not an object"))
    }
}

/// Schemas and templates that would be refused (`--check-extension`).
pub(crate) fn check(m: &Manifest, files: &Contents) -> Vec<String> {
    let mut out = Vec::new();
    for s in &m.contributes.schemas {
        let problem = match &s.schema {
            SchemaSource::File(path) => match files.get(path) {
                None => Some(format!("{path} is missing")),
                Some(bytes) if bytes.len() > MAX_SCHEMA_FILE => Some(format!(
                    "{path} is larger than {} KiB",
                    MAX_SCHEMA_FILE >> 10
                )),
                Some(bytes) => parse_schema(path, bytes).err(),
            },
            SchemaSource::Bundled(id) => bundled(id).err(),
        };
        out.extend(problem.map(|p| format!("schema `{}`: {p}", s.id)));
    }
    for t in &m.contributes.run_templates {
        if let Err(p) = configuration(t) {
            out.push(format!("run template `{}`: {p}", t.id));
        }
    }
    for r in &m.contributes.references {
        if let Err(p) = crate::session::file_references::compile(r) {
            out.push(format!("reference `{}`: {p}", r.id));
        }
    }
    out
}

fn bundled(id: &str) -> Result<SchemaRef, String> {
    match ide_schemas::bundled::find(id) {
        Some(b) if b.id == id => Ok(SchemaRef::Bundled(b.id)),
        _ => Err(format!("this build has no built-in schema `{id}`")),
    }
}

impl Ide {
    /// Bring the schema associations and run templates in step with the
    /// enabled extensions. An entry that cannot be used is reported once
    /// and left out; the extension's others stay.
    pub(crate) fn follow_extension_data(&mut self, c: &ActiveContributions) {
        let mut problems: Vec<(String, String)> = Vec::new();
        let mut schemas = Vec::new();
        for s in &c.schemas {
            let schema = match &s.item.schema {
                SchemaSource::Bundled(id) => bundled(id),
                SchemaSource::File(path) => self
                    .extension_folder(&s.extension_id)
                    .map(|folder| SchemaRef::Packaged {
                        folder,
                        path: path.clone(),
                        label: s.item.label.clone(),
                    })
                    .ok_or_else(|| "a built-in extension has no schema files".to_owned()),
            };
            match schema {
                Ok(schema) => schemas.push(ContributedSchema {
                    extension: s.extension_id.clone(),
                    id: s.item.id.clone(),
                    files: s.item.files.clone(),
                    schema,
                }),
                Err(e) => problems.push((
                    s.extension_id.clone(),
                    format!("schema `{}`: {e}", s.item.id),
                )),
            }
        }
        let mut templates = Vec::new();
        for t in &c.run_templates {
            match configuration(&t.item) {
                Ok(config) => templates.push(RunTemplate {
                    extension: t.extension_id.clone(),
                    config,
                }),
                Err(e) => problems.push((
                    t.extension_id.clone(),
                    format!("run template `{}`: {e}", t.item.id),
                )),
            }
        }
        let mut references = Vec::new();
        for r in &c.references {
            match crate::session::file_references::compile(&r.item) {
                Ok(compiled) => references.push((r.item.clone(), compiled)),
                Err(e) => problems.push((
                    r.extension_id.clone(),
                    format!("reference `{}`: {e}", r.item.id),
                )),
            }
        }
        let (written, compiled) = references.into_iter().unzip();
        if self.supporting.contributed_references != written {
            self.supporting.contributed_references = written;
            self.supporting.references = compiled;
        }
        self.supporting.templates = c
            .templates
            .iter()
            .map(|t| {
                let files = (!t.item.files.is_empty())
                    .then(|| ide_schemas::FilePatterns::new(&t.item.files));
                (t.item.clone(), files)
            })
            .collect();
        if schemas != self.supporting.contributed_schemas {
            self.supporting.contributed_schemas = schemas;
            self.rebuild_schema_associations();
        }
        if templates != self.run_configs.templates {
            self.run_configs.templates = templates;
            self.mark(crate::invalidations::Invalidation::RunConfigurations);
        }
        // Said again only when something about them changes.
        if problems != self.supporting.contribution_problems {
            for (extension, problem) in &problems {
                self.extensions.note_error(extension, problem);
                self.notices
                    .push(Notice::Warning(format!("{extension}: {problem}")));
            }
            self.supporting.contribution_problems = problems;
        }
    }

    /// Where an enabled extension's files are; `None` for one compiled in.
    pub(crate) fn extension_folder(&self, id: &str) -> Option<PathBuf> {
        let record = self
            .extensions
            .records()
            .iter()
            .find(|r| r.id == id && r.is_enabled())?;
        match &record.source {
            ExtensionSource::User(path) => Some(PathBuf::from(path)),
            ExtensionSource::Bundled => None,
        }
    }

    /// Configurations the enabled extensions offer to start from, in the
    /// extensions' order. Each has an id free in this workspace.
    pub fn run_configuration_templates(&self) -> Vec<RunTemplate> {
        self.run_configs
            .templates
            .iter()
            .map(|t| {
                let mut t = t.clone();
                t.config.id = self.free_run_id(&t.config.id);
                t
            })
            .collect()
    }
}
