//! Project and File Templates (`sorite.scaffolding`, P4E-039): the host's
//! side. It lists the catalogue and the person's own templates, asks the
//! project for answers, and makes a reviewed change of what a template
//! fills in. A file that is there is never replaced, and no tool runs.

use std::collections::BTreeMap;
use std::io;
use std::path::{Component, Path, PathBuf};
use std::sync::Arc;

use ide_languages::blueprints::{Answers, Blueprint, ParameterKind, Purpose, spell};
use ide_languages::project_templates::{
    ListedBlueprint, MAX_TEMPLATES, ProjectTemplate, Registration, Scaffold, TemplateProvider,
};
use ide_scaffolding::suggest::{self, Files};
use ide_scaffolding::{Catalogue, MAX_TEMPLATE_BYTES, PROVIDER};

pub use ide_scaffolding::parse;

use super::scratchpads::new_private_file;
use super::{DocumentId, Ide};
use crate::commands::{CommandContext, CommandDescriptor, CommandSource};
use crate::invalidations::Invalidation;
use crate::resources::{ResourceOp, ResourcePreview};
use crate::transaction::{
    ChangeTarget, EditProposal, FileChange, FilePreview, ProposalSource, TextChange,
};

pub const EXTENSION: &str = "sorite.scaffolding";
pub const NEW: &str = "sorite.scaffolding.new";
pub const FROM_FILE: &str = "sorite.scaffolding.from-file";
pub const IMPORT: &str = "sorite.scaffolding.import";
pub const OWN_LIST: &str = "sorite.scaffolding.own";
const COMMAND_OWNER: &str = "sorite.scaffolding";
/// The local id of the provider of the person's own templates.
const OWN: &str = "own";

/// Largest file that is read for a suggestion.
const MAX_LOOKED_AT: usize = 256 * 1024;
/// Names of a folder that are looked at.
const MAX_NAMES: usize = 5_000;

/// A file of the person's template folder.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OwnTemplate {
    pub file: PathBuf,
    /// Or what is wrong with it.
    pub read: Result<Arc<Blueprint>, String>,
}

#[derive(Debug, Default)]
pub(crate) struct FileTemplates {
    on: bool,
    own: Vec<OwnTemplate>,
}

/// The person's own, as last read.
#[derive(Debug)]
struct Own(Vec<Arc<Blueprint>>);

impl TemplateProvider for Own {
    fn id(&self) -> &str {
        OWN
    }

    fn label(&self) -> &str {
        "Yours"
    }

    fn templates(&self) -> Vec<ProjectTemplate> {
        Vec::new()
    }

    fn scaffold(&self, _template: &str, _name: &str) -> Result<Scaffold, String> {
        Err("no such template".into())
    }

    fn blueprints(&self) -> Vec<Arc<Blueprint>> {
        self.0.clone()
    }
}

/// The answers to begin with, and for those that the project suggests why.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct FirstAnswers {
    pub answers: Answers,
    pub why: BTreeMap<String, String>,
}

/// One file that a template makes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DraftFile {
    /// Within its workspace folder.
    pub label: String,
    pub text: String,
    /// Something has that name already.
    pub taken: bool,
}

/// What a template makes, as it is shown before anything is.
#[derive(Debug, Clone)]
pub struct Draft {
    pub files: Vec<DraftFile>,
    /// Folders that are made with them.
    pub folders: Vec<String>,
    open: Option<PathBuf>,
    change: Option<Change>,
}

#[derive(Debug, Clone)]
struct Change {
    proposal: EditProposal,
    files: Vec<FilePreview>,
    resources: Vec<ResourcePreview>,
}

impl Draft {
    /// Whether it can be made: no name is taken.
    pub fn is_free(&self) -> bool {
        self.change.is_some()
    }
}

fn commands() -> [CommandDescriptor; 4] {
    let frontend = |id: &str, title: &str, context: &[CommandContext]| {
        CommandDescriptor::frontend(COMMAND_OWNER, id, title, "Templates", context)
    };
    let (folder, editor) = (CommandContext::Workspace, CommandContext::Editor);
    [
        frontend(NEW, "New From Template\u{2026}", &[folder]),
        frontend(FROM_FILE, "New Template From This File\u{2026}", &[editor]),
        frontend(IMPORT, "Import Template\u{2026}", &[]),
        frontend(OWN_LIST, "Your Templates\u{2026}", &[]),
    ]
}

/// The project's files, with the text that an editor has.
struct Project<'a>(&'a Ide);

impl Files for Project<'_> {
    fn text(&self, path: &Path) -> Option<String> {
        if let Some(doc) = self.0.documents.values().find(|d| d.path == path) {
            let text = doc.text.text();
            return (text.len() <= MAX_LOOKED_AT).then(|| text.to_string());
        }
        let (bytes, _) = crate::fsio::read_bounded(path, MAX_LOOKED_AT).ok()?;
        String::from_utf8(bytes).ok()
    }

    fn names(&self, folder: &Path) -> Vec<String> {
        let entries = std::fs::read_dir(folder).into_iter().flatten().flatten();
        let mut names: Vec<String> = entries
            .take(MAX_NAMES)
            .filter_map(|e| e.file_name().into_string().ok())
            .collect();
        names.sort();
        names
    }
}

/// The TOML files of `folder`, in order, each read and checked.
fn read_own(folder: &Path) -> Vec<OwnTemplate> {
    let entries = std::fs::read_dir(folder).into_iter().flatten().flatten();
    let mut files: Vec<PathBuf> = entries
        .filter(|e| e.file_type().is_ok_and(|t| t.is_file()))
        .map(|e| e.path())
        .filter(|p| p.extension().is_some_and(|e| e == "toml"))
        .collect();
    files.sort();
    let read = |(n, file): (usize, PathBuf)| {
        let read = if n >= MAX_TEMPLATES {
            Err(format!("only the first {MAX_TEMPLATES} files are read"))
        } else {
            read_one(&file).map(Arc::new)
        };
        OwnTemplate { file, read }
    };
    files.into_iter().enumerate().map(read).collect()
}

fn read_one(file: &Path) -> Result<Blueprint, String> {
    let (bytes, _) =
        crate::fsio::read_bounded(file, MAX_TEMPLATE_BYTES).map_err(|e| e.to_string())?;
    let text = String::from_utf8(bytes).map_err(|_| "it is not UTF-8 text")?;
    let mut read = ide_scaffolding::parse(&text)?;
    let stem = file.file_stem().unwrap_or_default();
    read.id = stem.to_string_lossy().into_owned();
    Ok(read)
}

impl Ide {
    /// Register the commands and the templates while the extension is on.
    pub(crate) fn file_templates_sync(&mut self) {
        let records = self.extensions.records().iter();
        let want = records
            .into_iter()
            .any(|r| r.id == EXTENSION && r.is_enabled());
        if want == self.file_templates.on {
            return;
        }
        self.file_templates = FileTemplates {
            on: want,
            own: Vec::new(),
        };
        if want {
            for err in self.register_commands(commands()) {
                debug_assert!(false, "template command: {err}");
            }
            let catalogue = Registration::built_in(EXTENSION, Arc::new(Catalogue));
            self.register_project_template_provider(catalogue);
        } else {
            for command in commands() {
                let owner = CommandSource::Frontend(COMMAND_OWNER.into());
                self.unregister_command(&command.id, &owner);
            }
            for provider in [PROVIDER, OWN] {
                let id = format!("{EXTENSION}/{provider}");
                self.scaffolds.registry.unregister(&id);
            }
            self.mark(Invalidation::Registry {
                registry: crate::contracts::RegistryKind::Providers,
            });
        }
    }

    /// The folder of the person's own templates.
    pub fn own_templates_folder(&self) -> PathBuf {
        self.paths.file_templates()
    }

    /// Read the person's own templates again, which a list of templates
    /// needs first. Nothing watches the folder.
    pub fn read_own_templates(&mut self) {
        if !self.file_templates.on {
            return;
        }
        let own = read_own(&self.own_templates_folder());
        if own == self.file_templates.own {
            return;
        }
        self.scaffolds
            .registry
            .unregister(&format!("{EXTENSION}/{OWN}"));
        let good = own.iter().filter_map(|o| o.read.clone().ok()).collect();
        self.file_templates.own = own;
        let provider = Registration::built_in(EXTENSION, Arc::new(Own(good)));
        self.register_project_template_provider(provider);
    }

    /// The files of the template folder, as last read.
    pub fn own_templates(&self) -> &[OwnTemplate] {
        &self.file_templates.own
    }

    /// Whether the template is one of the person's own.
    pub fn is_own_template(&self, listed: &ListedBlueprint) -> bool {
        listed.provider == format!("{EXTENSION}/{OWN}")
    }

    /// The templates that make files inside a project, those first that
    /// have a language of `folder` or of the projects it lies in; with
    /// whether they have.
    pub fn file_blueprints(&self, folder: &Path) -> Vec<(ListedBlueprint, bool)> {
        let here = self.owner_root(folder).map_or_else(Vec::new, |root| {
            suggest::languages(root.root(), folder, &Project(self))
        });
        let fits = |b: &ListedBlueprint| {
            let mut of = b.blueprint.languages.iter();
            of.any(|l| here.contains(&l.as_str()))
        };
        let all = self.scaffolds.registry.blueprints().into_iter();
        let mut out: Vec<_> = all
            .filter(|b| b.blueprint.purpose == Purpose::Files)
            .map(|b| {
                let fits = fits(&b);
                (b, fits)
            })
            .collect();
        out.sort_by_key(|(_, fits)| !fits);
        out
    }

    /// The folder `below` of the workspace folder `root`, as typed. It need
    /// not be there.
    ///
    /// # Errors
    ///
    /// When it is not within the workspace.
    pub fn template_folder(&self, root: &Path, below: &str) -> Result<PathBuf, String> {
        let mut out = root.to_path_buf();
        for part in Path::new(below.trim()).components() {
            match part {
                Component::Normal(name) => out.push(name),
                Component::CurDir => {}
                _ => return Err(format!("{} is not within the project.", below.trim())),
            }
        }
        let there = out.ancestors().find(|p| p.exists());
        let real = there.and_then(|p| crate::workspace::canonicalize(p).ok());
        match (there, real) {
            (Some(there), Some(real)) if self.owner_root(&real).is_some() => {
                if !real.is_dir() {
                    return Err(format!("{} is not a folder.", there.display()));
                }
                let rest = out.strip_prefix(there).unwrap_or(Path::new(""));
                Ok(if rest.as_os_str().is_empty() {
                    real
                } else {
                    real.join(rest)
                })
            }
            _ => Err(format!("{} is not within the project.", below.trim())),
        }
    }

    /// The answers to begin with: the template's own, and those that the
    /// files around `folder` suggest. Without a folder, the template's own.
    pub fn first_answers(&self, blueprint: &Blueprint, folder: Option<&Path>) -> FirstAnswers {
        let mut out = FirstAnswers::default();
        let root = folder.and_then(|f| self.owner_root(f));
        for p in &blueprint.parameters {
            let found = match (folder, &root) {
                (Some(folder), Some(root)) if !p.suggest.is_empty() => {
                    suggest::suggest(&p.suggest, root.root(), folder, &Project(self))
                }
                _ => None,
            };
            if let Some(found) = found.filter(|f| p.refuse(&f.answer).is_none()) {
                out.answers.insert(p.id.clone(), found.answer);
                out.why.insert(p.id.clone(), found.why);
                continue;
            }
            let first = match p.kind {
                ParameterKind::Choice if p.default.is_empty() => {
                    p.choices.first().cloned().unwrap_or_default()
                }
                _ => p.default.clone(),
            };
            out.answers.insert(p.id.clone(), first);
        }
        out
    }

    /// What the template `id` makes in `folder` with `answers`. Nothing is
    /// made.
    ///
    /// # Errors
    ///
    /// What an answer lacks, or why the change cannot be.
    pub fn draft_from_template(
        &self,
        id: &str,
        folder: &Path,
        answers: &Answers,
    ) -> Result<Draft, String> {
        let all = self.scaffolds.registry.blueprints();
        let listed = all
            .into_iter()
            .find(|b| b.id == id && b.blueprint.purpose == Purpose::Files)
            .ok_or("This template is not there any more.")?;
        let root = self
            .owner_root(folder)
            .ok_or("The folder is outside the workspace.")?;
        let label = |path: &Path| {
            let below = path.strip_prefix(root.root()).unwrap_or(path).iter();
            let parts: Vec<_> = below.map(|p| p.to_string_lossy()).collect();
            parts.join("/")
        };
        let made = listed.blueprint.fill(answers)?;
        let at = |path: &str| path.split('/').fold(folder.to_path_buf(), |p, n| p.join(n));
        let mut folders: Vec<PathBuf> = Vec::new();
        let (mut files, mut changes, mut empty) = (Vec::new(), Vec::new(), Vec::new());
        for file in made.files {
            let path = at(&file.path);
            let above = path.ancestors().skip(1);
            let mut missing: Vec<&Path> = above
                .take_while(|p| std::fs::symlink_metadata(p).is_err())
                .collect();
            missing.reverse();
            for dir in missing {
                if !folders.iter().any(|f| f == dir) {
                    folders.push(dir.to_path_buf());
                }
            }
            let open = self.documents.values().any(|d| d.path == path);
            files.push(DraftFile {
                label: label(&path),
                text: file.text.clone(),
                taken: open || std::fs::symlink_metadata(&path).is_ok(),
            });
            if file.text.is_empty() {
                empty.push(ResourceOp::CreateFile { path });
            } else {
                changes.push(FileChange {
                    target: ChangeTarget::NewFile { path },
                    edits: vec![TextChange::chars(0..0, file.text)],
                });
            }
        }
        let change = if files.iter().any(|f| f.taken) {
            None
        } else {
            let makes = folders.iter().cloned();
            let makes = makes.map(|path| ResourceOp::CreateFolder { path });
            let proposal = EditProposal {
                kind: Default::default(),
                title: format!("New {}", listed.blueprint.name),
                source: ProposalSource::User,
                explanation: format!("From the template {}.", listed.blueprint.name),
                evidence: Vec::new(),
                resources: makes.chain(empty).collect(),
                changes,
            };
            let why = |all: Vec<crate::transaction::Conflict>| {
                let all: Vec<_> = all.iter().map(ToString::to_string).collect();
                all.join("; ")
            };
            Some(Change {
                files: self.preview_proposal(&proposal).map_err(why)?,
                resources: self.preview_proposal_resources(&proposal).map_err(why)?,
                proposal,
            })
        };
        Ok(Draft {
            files,
            folders: folders.iter().map(|f| label(f)).collect(),
            open: made.open.as_deref().map(at),
            change,
        })
    }

    /// Make what `draft` shows, as one change that can be undone: the files
    /// open unsaved, like those of any change. Returns the one to show.
    ///
    /// # Errors
    ///
    /// When something changed since the draft, and nothing is made.
    pub fn create_from_draft(&mut self, draft: &Draft) -> Result<Option<DocumentId>, String> {
        let change = draft.change.as_ref().ok_or("A file is there already.")?;
        self.apply_reviewed_with_resources(
            &change.proposal,
            &|_, _| true,
            &change.files,
            &change.resources,
        )
        .map_err(|all| {
            let all: Vec<_> = all.iter().map(ToString::to_string).collect();
            all.join("; ")
        })?;
        let open = draft.open.as_deref();
        let found = self.documents.values().find(|d| Some(&*d.path) == open);
        Ok(found.map(|d| d.id))
    }

    /// The open document as a template, its name as a question.
    ///
    /// # Errors
    ///
    /// When it cannot be one.
    pub fn template_from_document(&self, doc: DocumentId) -> Result<String, String> {
        let doc = self.documents.get(&doc).ok_or("The file is closed.")?;
        let language = Some(doc.language.as_str()).filter(|l| *l != "plaintext");
        ide_scaffolding::from_file(&doc.file_name(), &doc.text.text().to_string(), language)
    }

    /// The template `id` as a file, to begin one's own with.
    ///
    /// # Errors
    ///
    /// When it is not there.
    pub fn template_as_file(&self, id: &str) -> Result<String, String> {
        let all = self.scaffolds.registry.blueprints();
        let listed = all.iter().find(|b| b.id == id).ok_or("no such template")?;
        ide_scaffolding::write(&Blueprint {
            id: String::new(),
            ..(*listed.blueprint).clone()
        })
    }

    /// A template file that someone else wrote, read and checked.
    ///
    /// # Errors
    ///
    /// What is wrong with it.
    pub fn look_at_template(&self, file: &Path) -> Result<(Blueprint, String), String> {
        let (bytes, _) =
            crate::fsio::read_bounded(file, MAX_TEMPLATE_BYTES).map_err(|e| e.to_string())?;
        let text = String::from_utf8(bytes).map_err(|_| "it is not UTF-8 text")?;
        Ok((ide_scaffolding::parse(&text)?, text))
    }

    /// Keep `text` as a template of the person's own, in a new file.
    ///
    /// # Errors
    ///
    /// When it is not a template, or cannot be written.
    pub fn save_own_template(&mut self, text: &str) -> Result<PathBuf, String> {
        if !self.file_templates.on {
            return Err("Project and File Templates is off.".into());
        }
        let name = spell(&ide_scaffolding::parse(text)?.name, "kebab");
        let name = if name.is_empty() {
            "template"
        } else {
            name.as_str()
        };
        let folder = self.own_templates_folder();
        let said = |e: io::Error| format!("{}: {}.", folder.display(), crate::fsio::describe(&e));
        std::fs::create_dir_all(&folder).map_err(said)?;
        for n in 1..=99 {
            // Never a device's name, as `con` is.
            let file = match n {
                1 => format!("{name}-template.toml"),
                _ => format!("{name}-template-{n}.toml"),
            };
            let path = folder.join(file);
            match new_private_file(&path, text.as_bytes()) {
                Ok(()) => {
                    self.read_own_templates();
                    return Ok(path);
                }
                Err(e) if e.kind() == io::ErrorKind::AlreadyExists => {}
                Err(e) => return Err(said(e)),
            }
        }
        Err(format!("There are 99 templates called {name}."))
    }
}
