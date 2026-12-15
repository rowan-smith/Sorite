//! Project templates (Phase 3 035): the contract a "New project" entry
//! uses, admitted by contract id and version (ADR 0051).
//!
//! A template provider lists templates and turns one, with a project
//! name, into a [`Scaffold`]: a bounded set of text files with relative
//! paths. Providers only describe files. They never write, run a tool,
//! download or read the workspace; the host checks the scaffold
//! ([`check_scaffold`]) and writes it into a new folder the person chose.
//! Templates that need a tool (`cargo new`, `dotnet new`) are out of this
//! contract: they would run code and need the consent of a task.

use std::collections::BTreeSet;
use std::fmt;
use std::sync::Arc;

use ide_contracts::{
    AccessClass, ContractError, ContractId, ContractVersion, ExecutionTarget, Origin,
    ProviderHeader, QualifiedId, Sensitivity,
};

/// The project template contract.
pub const CONTRACT_ID: &str = "sorite.project.templates";
/// Version of [`TemplateProvider`] this build implements.
pub const CONTRACT_VERSION: ContractVersion = ContractVersion::new(1, 0);
/// Every provider method: it reads nothing of the workspace and returns
/// names and file text it made itself.
pub const TEMPLATES_ACCESS: AccessClass = AccessClass::Query(Sensitivity::Structure);
/// The owner part of first-party ids that have no extension of their own.
pub const BUILT_IN_EXTENSION: &str = "sorite.templates";

/// Templates kept from one provider.
pub const MAX_TEMPLATES: usize = 32;
/// Files in one scaffold.
pub const MAX_FILES: usize = 64;
/// Bytes of one scaffold file.
pub const MAX_FILE_BYTES: usize = 256 * 1024;
/// Bytes of all files of one scaffold.
pub const MAX_SCAFFOLD_BYTES: usize = 1024 * 1024;
/// Characters of a project name.
pub const MAX_NAME: usize = 64;
/// Folder depth of a scaffold path.
pub const MAX_DEPTH: usize = 8;

/// One template, as listed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProjectTemplate {
    /// Local id, unique within its provider (`binary`).
    pub id: String,
    pub name: String,
    pub description: String,
    /// Language ids the project uses (`rust`), for grouping and icons.
    pub languages: Vec<String>,
}

/// One file of a scaffold. `path` is relative, separated by `/`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ScaffoldFile {
    pub path: String,
    pub text: String,
}

/// What a template makes for one project name.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Scaffold {
    pub files: Vec<ScaffoldFile>,
    /// The file to show first, one of `files`.
    pub open: Option<String>,
}

/// Lists templates and makes scaffolds. Every method is
/// [`TEMPLATES_ACCESS`]; none writes, runs or sends anything.
pub trait TemplateProvider: Send + Sync + fmt::Debug {
    /// Local id (`project`); the registry qualifies it with its origin.
    fn id(&self) -> &str;
    fn label(&self) -> &str;
    fn contract_version(&self) -> ContractVersion {
        CONTRACT_VERSION
    }
    fn templates(&self) -> Vec<ProjectTemplate>;
    /// The files of `template` for a project called `name` (already
    /// checked with [`check_name`]).
    fn scaffold(&self, template: &str, name: &str) -> Result<Scaffold, String>;
}

/// A project name: a letter, then letters, digits, `-` or `_`; at most
/// [`MAX_NAME`]. It becomes a folder name on every platform.
pub fn check_name(name: &str) -> Result<(), String> {
    let mut chars = name.chars();
    let starts = chars.next().is_some_and(|c| c.is_ascii_alphabetic());
    if !starts
        || name.chars().count() > MAX_NAME
        || !chars.all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
    {
        return Err(format!(
            "a project name starts with a letter and has only letters, digits, - and _ (at most {MAX_NAME})"
        ));
    }
    Ok(())
}

/// Names Windows reserves for devices, in any letter case and with any
/// extension.
fn reserved(component: &str) -> bool {
    let stem = component
        .split('.')
        .next()
        .unwrap_or_default()
        .to_ascii_uppercase();
    matches!(stem.as_str(), "CON" | "PRN" | "AUX" | "NUL")
        || (stem.len() == 4
            && (stem.starts_with("COM") || stem.starts_with("LPT"))
            && stem.as_bytes()[3].is_ascii_digit())
}

/// Check a scaffold before anything is written: relative paths that stay
/// inside the new folder on every platform, no duplicates (in any letter
/// case), bounded counts and sizes, and `open` naming one of its files.
pub fn check_scaffold(scaffold: &Scaffold) -> Result<(), String> {
    if scaffold.files.is_empty() {
        return Err("the template made no files".into());
    }
    if scaffold.files.len() > MAX_FILES {
        return Err(format!("the template made more than {MAX_FILES} files"));
    }
    let mut seen = BTreeSet::new();
    let mut total = 0usize;
    for file in &scaffold.files {
        let p = &file.path;
        let parts: Vec<&str> = p.split('/').collect();
        let bad_part = |c: &str| {
            c.is_empty()
                || c == "."
                || c == ".."
                || c.ends_with('.')
                || c.ends_with(' ')
                || reserved(c)
                || c.chars()
                    .any(|ch| ch.is_control() || "\\:*?\"<>|".contains(ch))
        };
        if parts.len() > MAX_DEPTH || parts.iter().any(|c| bad_part(c)) {
            return Err(format!("the template names an unsafe path `{p}`"));
        }
        if !seen.insert(p.to_lowercase()) {
            return Err(format!("the template names `{p}` twice"));
        }
        if file.text.len() > MAX_FILE_BYTES {
            return Err(format!("`{p}` is larger than {MAX_FILE_BYTES} bytes"));
        }
        total += file.text.len();
    }
    // A file and a folder of one name.
    for file in &scaffold.files {
        let prefix = format!("{}/", file.path.to_lowercase());
        if seen.iter().any(|s| s.starts_with(&prefix)) {
            return Err(format!("`{}` is both a file and a folder", file.path));
        }
    }
    if total > MAX_SCAFFOLD_BYTES {
        return Err(format!(
            "the template's files are larger than {MAX_SCAFFOLD_BYTES} bytes"
        ));
    }
    if let Some(open) = &scaffold.open
        && !scaffold.files.iter().any(|f| &f.path == open)
    {
        return Err(format!(
            "the template opens `{open}`, which it did not make"
        ));
    }
    Ok(())
}

/// A provider offered for registration.
#[derive(Debug, Clone)]
pub struct Registration {
    pub provider: Arc<dyn TemplateProvider>,
    pub origin: Origin,
    /// The extension a built-in provider belongs to (`sorite.rust`);
    /// `None` is [`BUILT_IN_EXTENSION`].
    pub owner: Option<String>,
}

impl Registration {
    pub fn built_in(owner: &str, provider: Arc<dyn TemplateProvider>) -> Self {
        Self {
            provider,
            origin: Origin::BuiltIn,
            owner: Some(owner.to_owned()),
        }
    }
}

/// A provider that was not admitted, and why.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Refusal {
    pub provider: String,
    pub reason: String,
}

/// A template with the qualified id of its provider.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ListedTemplate {
    /// `provider id#template id` (`sorite.rust/project#binary`).
    pub id: String,
    pub provider: String,
    pub template: ProjectTemplate,
}

/// Admitted providers in registration order.
#[derive(Debug, Clone, Default)]
pub struct Registry {
    providers: Vec<(ProviderHeader, Arc<dyn TemplateProvider>)>,
    refused: Vec<Refusal>,
}

fn header(registration: &Registration) -> Result<ProviderHeader, ContractError> {
    let owner = match &registration.origin {
        Origin::BuiltIn => registration
            .owner
            .clone()
            .unwrap_or_else(|| BUILT_IN_EXTENSION.to_owned()),
        Origin::Extension { id } => id.to_string(),
        Origin::External { adapter, .. } => adapter.extension().to_owned(),
        other => {
            return Err(ContractError::Invalid {
                what: "origin".into(),
                reason: format!("unknown provider origin {other:?}"),
            });
        }
    };
    let header = ProviderHeader {
        id: QualifiedId::parse(&format!("{owner}/{}", registration.provider.id()))?,
        contract: ContractId::parse(CONTRACT_ID)?,
        version: registration.provider.contract_version(),
        origin: registration.origin.clone(),
        target: ExecutionTarget::Local,
    };
    header.admit(&ContractId::parse(CONTRACT_ID)?, CONTRACT_VERSION)?;
    Ok(header)
}

impl Registry {
    /// Admit one provider; a duplicate id or an unsupported contract
    /// version is refused and recorded.
    pub fn register(&mut self, registration: Registration) -> bool {
        let label = registration.provider.label().to_owned();
        match header(&registration) {
            Err(error) => {
                let reason = match &error {
                    ContractError::Version { offered, .. } => format!(
                        "{label} needs project template contract version {offered}; this build implements {CONTRACT_VERSION}"
                    ),
                    e => format!("{label} has an invalid id: {e}"),
                };
                self.refused.push(Refusal {
                    provider: registration.provider.id().to_owned(),
                    reason,
                });
                false
            }
            Ok(header) if self.providers.iter().any(|(h, _)| h.id == header.id) => {
                self.refused.push(Refusal {
                    provider: header.id.to_string(),
                    reason: format!("another provider already has the id `{}`", header.id),
                });
                false
            }
            Ok(header) => {
                self.providers.push((header, registration.provider));
                true
            }
        }
    }

    /// Remove every provider of `origin` (an extension disabled).
    pub fn unregister_origin(&mut self, origin: &Origin) -> usize {
        let before = self.providers.len();
        self.providers.retain(|(h, _)| &h.origin != origin);
        before - self.providers.len()
    }

    pub fn headers(&self) -> impl Iterator<Item = &ProviderHeader> {
        self.providers.iter().map(|(h, _)| h)
    }

    pub fn refused(&self) -> &[Refusal] {
        &self.refused
    }

    /// Every template, in provider then listing order; at most
    /// [`MAX_TEMPLATES`] per provider, the first of a repeated id.
    pub fn templates(&self) -> Vec<ListedTemplate> {
        let mut out = Vec::new();
        for (header, provider) in &self.providers {
            let mut ids = BTreeSet::new();
            for template in provider.templates().into_iter().take(MAX_TEMPLATES) {
                if template.id.is_empty() || !ids.insert(template.id.clone()) {
                    continue;
                }
                out.push(ListedTemplate {
                    id: format!("{}#{}", header.id, template.id),
                    provider: header.id.to_string(),
                    template,
                });
            }
        }
        out
    }

    /// The checked scaffold of template `id` (`provider#template`) for
    /// `name`.
    pub fn scaffold(&self, id: &str, name: &str) -> Result<Scaffold, String> {
        check_name(name)?;
        let (provider_id, template) = id.split_once('#').ok_or("no such template")?;
        let (_, provider) = self
            .providers
            .iter()
            .find(|(h, _)| h.id.to_string() == provider_id)
            .ok_or("no such template")?;
        if !provider.templates().iter().any(|t| t.id == template) {
            return Err("no such template".into());
        }
        let scaffold = provider.scaffold(template, name)?;
        check_scaffold(&scaffold)?;
        Ok(scaffold)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn files(paths: &[&str]) -> Scaffold {
        Scaffold {
            files: paths
                .iter()
                .map(|p| ScaffoldFile {
                    path: (*p).into(),
                    text: String::new(),
                })
                .collect(),
            open: None,
        }
    }

    #[test]
    fn names_and_paths_are_checked_for_every_platform() {
        assert!(check_name("hello-world_2").is_ok());
        for bad in ["", "2go", "a b", "a/b", "ä", "a..b", &"a".repeat(65)] {
            assert!(check_name(bad).is_err(), "{bad}");
        }
        assert!(check_scaffold(&files(&["README.md", "src/main.rs"])).is_ok());
        for bad in [
            "/abs",
            "../up",
            "a/../b",
            "a//b",
            "./a",
            "C:/x",
            "a\\b",
            "con.txt",
            "src/LPT1",
            "trailing.",
            "a/b/c/d/e/f/g/h/i",
        ] {
            assert!(check_scaffold(&files(&[bad])).is_err(), "{bad}");
        }
        assert!(check_scaffold(&files(&["a.md", "A.md"])).is_err());
        assert!(check_scaffold(&files(&["src", "src/main.rs"])).is_err());
        assert!(check_scaffold(&files(&[])).is_err());
        let mut open = files(&["a.md"]);
        open.open = Some("b.md".into());
        assert!(check_scaffold(&open).is_err());
        let big = Scaffold {
            files: (0..5)
                .map(|i| ScaffoldFile {
                    path: format!("f{i}"),
                    text: "x".repeat(MAX_FILE_BYTES),
                })
                .collect(),
            open: None,
        };
        assert!(check_scaffold(&big).is_err());
    }
}

/// A template written as data: files whose text may say `{{name}}`.
#[derive(Debug)]
pub struct StaticTemplate {
    pub id: &'static str,
    pub name: &'static str,
    pub description: &'static str,
    pub languages: &'static [&'static str],
    /// `(path, text)`; `{{name}}` in either becomes the project name.
    pub files: &'static [(&'static str, &'static str)],
    pub open: Option<&'static str>,
}

/// A provider of [`StaticTemplate`]s, for ecosystems whose templates are
/// plain files.
#[derive(Debug)]
pub struct StaticTemplates {
    pub id: &'static str,
    pub label: &'static str,
    pub templates: &'static [StaticTemplate],
}

impl TemplateProvider for StaticTemplates {
    fn id(&self) -> &str {
        self.id
    }

    fn label(&self) -> &str {
        self.label
    }

    fn templates(&self) -> Vec<ProjectTemplate> {
        self.templates
            .iter()
            .map(|t| ProjectTemplate {
                id: t.id.into(),
                name: t.name.into(),
                description: t.description.into(),
                languages: t.languages.iter().map(|l| (*l).to_owned()).collect(),
            })
            .collect()
    }

    fn scaffold(&self, template: &str, name: &str) -> Result<Scaffold, String> {
        let t = self
            .templates
            .iter()
            .find(|t| t.id == template)
            .ok_or("no such template")?;
        let fill = |s: &str| s.replace("{{name}}", name);
        Ok(Scaffold {
            files: t
                .files
                .iter()
                .map(|(path, text)| ScaffoldFile {
                    path: fill(path),
                    text: fill(text),
                })
                .collect(),
            open: t.open.map(fill),
        })
    }
}

/// A provider kept in a `static`.
impl<T: TemplateProvider + ?Sized> TemplateProvider for &'static T {
    fn id(&self) -> &str {
        (**self).id()
    }
    fn label(&self) -> &str {
        (**self).label()
    }
    fn contract_version(&self) -> ContractVersion {
        (**self).contract_version()
    }
    fn templates(&self) -> Vec<ProjectTemplate> {
        (**self).templates()
    }
    fn scaffold(&self, template: &str, name: &str) -> Result<Scaffold, String> {
        (**self).scaffold(template, name)
    }
}
