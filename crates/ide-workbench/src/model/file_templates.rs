//! What the dialogs of Project and File Templates (P4E-039) hold and say:
//! a template's questions with what the project answers, and the choice of
//! a template and a folder for New From Template.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::sync::Arc;

use ide_core::Ide;
use ide_core::file_templates::Draft;
use ide_language_api::blueprints::Answers;
pub use ide_language_api::blueprints::{Blueprint, Parameter, ParameterKind};
use ide_language_api::project_templates::ListedBlueprint;

/// A template's questions and their answers so far.
#[derive(Debug, Clone)]
pub struct Questions {
    pub blueprint: Arc<Blueprint>,
    answers: Answers,
    why: BTreeMap<String, String>,
    /// Answered by the person: a suggestion never replaces that.
    theirs: BTreeSet<String>,
    /// Just chosen: the name is asked for at once.
    pub fresh: bool,
}

impl Questions {
    /// With the template's own answers and what the files around `folder`
    /// suggest.
    pub fn new(ide: &Ide, blueprint: Arc<Blueprint>, folder: Option<&Path>) -> Self {
        let mut out = Self {
            blueprint,
            answers: Answers::new(),
            why: BTreeMap::new(),
            theirs: BTreeSet::new(),
            fresh: true,
        };
        out.suggest(ide, folder);
        out
    }

    /// Ask the project again, for another folder.
    pub fn suggest(&mut self, ide: &Ide, folder: Option<&Path>) {
        let first = ide.first_answers(&self.blueprint, folder);
        for (id, answer) in first.answers {
            if !self.theirs.contains(&id) {
                self.answers.insert(id, answer);
            }
        }
        self.why = first.why;
    }

    pub fn answers(&self) -> &Answers {
        &self.answers
    }

    pub fn answer(&self, id: &str) -> &str {
        self.answers.get(id).map_or("", String::as_str)
    }

    pub fn set(&mut self, id: &str, answer: String) {
        self.theirs.insert(id.to_owned());
        self.answers.insert(id.to_owned(), answer);
    }

    /// What is said below a question: what is wrong with an answer that the
    /// person gave, else where the answer is from, else the hint.
    pub fn note(&self, p: &Parameter) -> Option<(Tone, String)> {
        let theirs = self.theirs.contains(&p.id);
        if theirs && let Some(wrong) = p.refuse(self.answer(&p.id)) {
            return Some((Tone::Warning, wrong));
        }
        if !theirs && let Some(why) = self.why.get(&p.id) {
            let mut why = why.clone();
            why[..1].make_ascii_uppercase();
            return Some((Tone::Plain, format!("{why}.")));
        }
        (!p.hint.is_empty()).then(|| (Tone::Plain, p.hint.clone()))
    }

    /// The first thing that is missing or wrong.
    pub fn blocker(&self) -> Option<String> {
        let all = self.blueprint.parameters.iter();
        all.into_iter().find_map(|p| p.refuse(self.answer(&p.id)))
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Tone {
    Plain,
    Warning,
}

/// What a draft was made of, so that it is made again only for a change.
type DraftOf = (String, PathBuf, Answers);

/// New From Template: where, which one, and its questions.
#[derive(Debug)]
pub struct NewFromTemplate {
    pub roots: Vec<PathBuf>,
    pub root: usize,
    /// The folder within it, with `/`.
    pub below: String,
    pub search: String,
    templates: Vec<(ListedBlueprint, bool)>,
    chosen: Option<String>,
    pub questions: Option<Questions>,
    draft: Option<(DraftOf, Result<Draft, String>)>,
    /// The file of the draft that is shown.
    pub shown: usize,
    /// The folder that the rest was made for.
    fitted: Option<Result<PathBuf, String>>,
    /// What went wrong when it was to be made.
    pub failed: Option<String>,
}

impl NewFromTemplate {
    /// For `folder`, or the workspace's first.
    pub fn new(ide: &mut Ide, folder: Option<&Path>) -> Self {
        ide.read_own_templates();
        let roots: Vec<PathBuf> = ide.roots().iter().map(|r| r.root().to_path_buf()).collect();
        let (root, below) = folder
            .and_then(|f| {
                roots.iter().enumerate().find_map(|(n, root)| {
                    let parts: Vec<_> = f.strip_prefix(root).ok()?.iter().collect();
                    let parts: Vec<_> = parts.iter().map(|p| p.to_string_lossy()).collect();
                    Some((n, parts.join("/")))
                })
            })
            .unwrap_or_default();
        let mut out = Self {
            roots,
            root,
            below,
            search: String::new(),
            templates: Vec::new(),
            chosen: None,
            questions: None,
            draft: None,
            shown: 0,
            fitted: None,
            failed: None,
        };
        out.refresh(ide);
        out
    }

    /// Bring everything in step with what the person chose and typed.
    pub fn refresh(&mut self, ide: &Ide) {
        let folder = match self.roots.get(self.root) {
            Some(root) => ide.template_folder(root, &self.below),
            None => Err("Open a folder first.".into()),
        };
        if self.fitted.as_ref() != Some(&folder) {
            if let Ok(folder) = &folder {
                self.templates = ide.file_blueprints(folder);
                if let Some(q) = &mut self.questions {
                    q.suggest(ide, Some(folder));
                }
            }
            self.fitted = Some(folder.clone());
        }
        let (Some(id), Some(q), Ok(folder)) = (&self.chosen, &self.questions, folder) else {
            self.draft = None;
            return;
        };
        if q.blocker().is_some() {
            self.draft = None;
            return;
        }
        let of = (id.clone(), folder, q.answers().clone());
        if self.draft.as_ref().is_none_or(|(before, _)| *before != of) {
            let made = ide.draft_from_template(&of.0, &of.1, &of.2);
            self.draft = Some((of, made));
            self.failed = None;
        }
    }

    /// The templates with the searched words, and whether the folder has
    /// one of their languages.
    pub fn listed(&self) -> impl Iterator<Item = (&ListedBlueprint, bool)> {
        let wanted = self.search.to_lowercase();
        self.templates.iter().filter_map(move |(t, here)| {
            let b = &t.blueprint;
            let all = format!("{} {} {}", b.name, b.description, b.languages.join(" "));
            let all = all.to_lowercase();
            let fits = wanted.split_whitespace().all(|w| all.contains(w));
            fits.then_some((t, *here))
        })
    }

    pub fn chosen(&self) -> Option<&ListedBlueprint> {
        let id = self.chosen.as_ref()?;
        self.templates.iter().map(|(t, _)| t).find(|t| t.id == *id)
    }

    /// Choose a template. A name that was typed for another stays.
    pub fn choose(&mut self, ide: &Ide, id: &str) {
        let Some((t, _)) = self.templates.iter().find(|(t, _)| t.id == id) else {
            return;
        };
        let folder = self.fitted.as_ref().and_then(|f| f.as_ref().ok());
        let mut next = Questions::new(ide, Arc::clone(&t.blueprint), folder.map(|f| &**f));
        if let Some(before) = &self.questions
            && before.theirs.contains("name")
            && let Some(p) = next.blueprint.parameter("name")
            && p.refuse(before.answer("name")).is_none()
        {
            next.set("name", before.answer("name").to_owned());
        }
        self.chosen = Some(id.to_owned());
        self.questions = Some(next);
        self.shown = 0;
        self.refresh(ide);
    }

    pub fn draft(&self) -> Option<&Draft> {
        self.draft.as_ref()?.1.as_ref().ok()
    }

    /// Why nothing can be made yet, for the person.
    pub fn blocker(&self) -> Option<(Tone, String)> {
        if let Some(Err(why)) = &self.fitted {
            return Some((Tone::Warning, why.clone()));
        }
        let Some(q) = &self.questions else {
            return Some((Tone::Plain, "Choose a template.".into()));
        };
        if let Some(why) = q.blocker() {
            return Some((Tone::Plain, why));
        }
        match &self.draft {
            Some((_, Err(why))) => Some((Tone::Warning, why.clone())),
            Some((_, Ok(d))) if !d.is_free() => {
                let taken = d.files.iter().filter(|f| f.taken);
                let taken: Vec<_> = taken.map(|f| f.label.as_str()).collect();
                let are = if taken.len() == 1 { "is" } else { "are" };
                let text = format!("{} {are} there already.", taken.join(", "));
                Some((Tone::Warning, text))
            }
            _ => None,
        }
    }
}

/// What is known of a template besides its name: its version, licence and
/// what it needs.
pub fn about(b: &Blueprint) -> String {
    let mut parts = Vec::new();
    if !b.description.is_empty() {
        parts.push(b.description.clone());
    }
    if !b.needs.is_empty() {
        parts.push(format!("Needs: {}", b.needs));
    }
    let mut small = Vec::new();
    if !b.version.is_empty() {
        small.push(format!("Version {}", b.version));
    }
    if !b.licence.is_empty() {
        small.push(format!("licence of what it makes: {}", b.licence));
    }
    if !small.is_empty() {
        parts.push(format!("{}.", small.join(", ")));
    }
    parts.join(" ")
}

/// What is made, in a line.
pub fn makes(draft: &Draft) -> String {
    let files = draft.files.len();
    let files = if files == 1 {
        "1 file".to_owned()
    } else {
        format!("{files} files")
    };
    match draft.folders.len() {
        0 => format!("Makes {files}."),
        1 => format!("Makes {files} and the folder {}.", draft.folders[0]),
        _ => format!(
            "Makes {files} and the folders {}.",
            draft.folders.join(", ")
        ),
    }
}
