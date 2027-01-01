//! The welcome page and the New Project form (Phase 3 035).
//!
//! The welcome page is the editor area with no folder open: New Project,
//! Clone, Open Folder, Open Workspace, and the recent projects (pinned
//! first, then most recent, each with whether it is still there). The
//! core keeps the list (`Ide::recent_projects`) shared by every window;
//! this model reads it after an `Invalidation::RecentProjects` and keeps
//! the search.
//!
//! The New Project form lists the registered templates. A file template
//! is made at once by the core; a tool template (`cargo new`,
//! `dotnet new`) is first previewed (program, arguments, variables,
//! working folder, destination, what it does and does not do), and runs
//! only when the person accepts that exact preview. Nothing is opened,
//! trusted or started by making a project.

use std::path::{Path, PathBuf};

use super::file_templates::Questions;
use ide_core::Ide;
use ide_core::project_templates::{
    CreatedProject, GeneratorPreview, GeneratorRun, GeneratorRunId, GeneratorState,
};
use ide_core::recent_projects::{Availability, RecentKind, RecentProject};
use ide_language_api::project_templates::ListedTemplate;
pub use ide_language_api::project_templates::TemplateKind;

/// Recent projects shown on the welcome page.
pub const MAX_SHOWN: usize = 50;

/// The welcome page's state.
#[derive(Debug, Default)]
pub struct Welcome {
    pub recent: Vec<RecentProject>,
    pub query: String,
    pub problem: Option<String>,
    stale: bool,
    visible: bool,
    /// Reads, for tests: nothing is read while a folder is open.
    pub reads: u64,
}

impl Welcome {
    pub fn stale(&mut self) {
        self.stale = true;
    }

    /// Follow whether the page is shown (no folder open).
    pub fn follow(&mut self, ide: &Ide, shown: bool) {
        if shown && !self.visible {
            self.stale = true;
        }
        self.visible = shown;
        if shown && self.stale {
            self.stale = false;
            self.read(ide);
        }
    }

    fn read(&mut self, ide: &Ide) {
        self.recent = ide.search_recent_projects(&self.query);
        self.recent.truncate(MAX_SHOWN);
        self.problem = ide.recent_projects_problem().map(str::to_owned);
        self.reads += 1;
    }

    pub fn search(&mut self, ide: &Ide, query: String) {
        self.query = query;
        self.read(ide);
    }
}

/// A recent project's second line: where it is, its languages, and
/// whether it is missing.
pub fn recent_detail(p: &RecentProject) -> String {
    let mut text = p.entry.path.to_string_lossy().into_owned();
    if p.entry.kind == RecentKind::Workspace {
        text.push_str(" · workspace file");
    }
    if !p.entry.languages.is_empty() {
        text.push_str(&format!(" · {}", p.entry.languages.join(", ")));
    }
    match p.availability {
        Availability::Available => {}
        Availability::Missing => text.push_str(" · missing (moved or deleted?)"),
        Availability::Unusable => text.push_str(" · cannot be opened"),
    }
    text
}

/// A recent project's title: its label, else its name.
pub fn recent_title(p: &RecentProject) -> &str {
    p.entry
        .label
        .as_deref()
        .filter(|l| !l.trim().is_empty())
        .unwrap_or(&p.entry.name)
}

/// Where the New Project form is.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Step {
    /// Choosing a template, a name and a folder.
    Choose,
    /// A tool template's preview, waiting for the person's consent.
    Review(Box<GeneratorPreview>),
    /// The tool runs.
    Running(GeneratorRunId),
    /// Made: open it?
    Created(CreatedProject),
}

/// The New Project form.
#[derive(Debug, Clone)]
pub struct NewProject {
    pub templates: Vec<ListedTemplate>,
    /// `provider#template`.
    pub template: Option<String>,
    pub name: String,
    pub parent: String,
    pub step: Step,
    pub error: Option<String>,
    /// The run's output, once it ended.
    pub output: String,
    /// The chosen template's questions, when it has some (P4E-039).
    pub questions: Option<Questions>,
}

impl NewProject {
    /// A form over the registered templates, the first one chosen, in
    /// `parent` (the person's usual projects folder, when known).
    pub fn new(ide: &mut Ide, parent: Option<&Path>) -> Self {
        ide.read_own_templates();
        let templates = ide.project_templates();
        let mut form = Self {
            template: templates.first().map(|t| t.id.clone()),
            templates,
            name: String::new(),
            parent: parent
                .map(|p| p.to_string_lossy().into_owned())
                .unwrap_or_default(),
            step: Step::Choose,
            error: None,
            output: String::new(),
            questions: None,
        };
        form.ask(ide);
        form
    }

    /// Choose the template `id`, with its questions.
    pub fn choose(&mut self, ide: &Ide, id: &str) {
        self.template = Some(id.to_owned());
        self.ask(ide);
    }

    fn ask(&mut self, ide: &Ide) {
        let id = self.template.as_deref();
        let asks = id.and_then(|id| ide.project_blueprint(id));
        self.questions = asks.map(|b| Questions::new(ide, b, None));
    }

    pub fn chosen(&self) -> Option<&ListedTemplate> {
        let id = self.template.as_deref()?;
        self.templates.iter().find(|t| t.id == id)
    }

    /// Whether the chosen template runs the ecosystem's tool.
    pub fn is_tool(&self) -> bool {
        self.chosen()
            .is_some_and(|t| t.template.kind == TemplateKind::Tool)
    }

    /// Why the form cannot go on yet (`None`: it can). The core checks
    /// again, and more (paths, reserved names, existing folders).
    pub fn blocker(&self) -> Option<String> {
        if self.chosen().is_none() {
            return Some("Choose a template.".into());
        }
        if !valid_name(self.name.trim()) {
            return Some("The name starts with a letter, then letters, digits, - or _.".into());
        }
        if self.parent.trim().is_empty() {
            return Some("Choose the folder to put the project in.".into());
        }
        self.questions.as_ref().and_then(Questions::blocker)
    }

    /// The new folder's path, as the form reads.
    pub fn destination(&self) -> PathBuf {
        Path::new(self.parent.trim()).join(self.name.trim())
    }

    /// Create (a file template) or preview (a tool template).
    pub fn next(&mut self, ide: &mut Ide) {
        if let Some(why) = self.blocker() {
            self.error = Some(why);
            return;
        }
        let Some(t) = self.chosen().cloned() else {
            return;
        };
        let parent = PathBuf::from(self.parent.trim());
        let name = self.name.trim().to_owned();
        self.error = None;
        match t.template.kind {
            TemplateKind::Files => {
                let none = Default::default();
                let answers = self.questions.as_ref().map_or(&none, Questions::answers);
                match ide.create_project_with(&t.id, &name, &parent, answers) {
                    Ok(created) => self.step = Step::Created(created),
                    Err(e) => self.error = Some(e),
                }
            }
            TemplateKind::Tool => match ide.preview_project_generator(&t.id, &name, &parent) {
                Ok(preview) => self.step = Step::Review(Box::new(preview)),
                Err(e) => self.error = Some(e),
            },
        }
    }

    /// Run the reviewed tool (the person accepted the preview shown).
    pub fn run(&mut self, ide: &mut Ide) {
        let Step::Review(preview) = &self.step else {
            return;
        };
        match ide.run_project_generator(preview) {
            Ok(id) => {
                self.error = None;
                self.step = Step::Running(id);
            }
            Err(e) => {
                self.error = Some(e);
                self.step = Step::Choose;
            }
        }
    }

    /// Back from the review, or after a failure, to change the choice.
    pub fn back(&mut self) {
        self.step = Step::Choose;
    }

    pub fn cancel_run(&mut self, ide: &mut Ide) {
        if let Step::Running(id) = self.step {
            ide.cancel_project_generator(id);
        }
    }

    /// Follow a running tool: its end state, after
    /// `Invalidation::ProjectGenerators`.
    pub fn follow(&mut self, ide: &Ide) {
        let Step::Running(id) = self.step else {
            return;
        };
        let Some(run) = ide
            .project_generator_runs()
            .into_iter()
            .find(|r| r.id == id)
        else {
            return;
        };
        let GeneratorRun { state, output, .. } = run;
        match state {
            GeneratorState::Running => {}
            GeneratorState::Created(created) => {
                self.output = output;
                self.step = Step::Created(created);
            }
            GeneratorState::Failed(why) => {
                self.output = output;
                self.error = Some(why);
                self.step = Step::Choose;
            }
            GeneratorState::Cancelled => {
                self.output = output;
                self.error = Some("The tool was stopped; nothing was made.".into());
                self.step = Step::Choose;
            }
        }
    }
}

/// The name rule of the core, for immediate feedback: a letter, then
/// letters, digits, `-` and `_`.
pub fn valid_name(name: &str) -> bool {
    let mut chars = name.chars();
    chars.next().is_some_and(|c| c.is_alphabetic())
        && chars.all(|c| c.is_alphanumeric() || c == '-' || c == '_')
}

/// A template's line in the list: its name and how it makes the project.
pub fn template_text(t: &ListedTemplate) -> String {
    match t.template.kind {
        TemplateKind::Files => t.template.name.clone(),
        TemplateKind::Tool => format!("{} (runs the ecosystem's tool)", t.template.name),
    }
}

/// The review's lines: exactly what will run, then what it does and
/// does not do.
pub fn preview_lines(p: &GeneratorPreview) -> Vec<(&'static str, String)> {
    let mut lines = vec![
        ("Program", p.program.to_string_lossy().into_owned()),
        ("Arguments", p.args.join(" ")),
    ];
    for (k, v) in &p.env {
        lines.push(("Variable", format!("{k}={v}")));
    }
    lines.push(("Runs in", p.working_folder.to_string_lossy().into_owned()));
    lines.push(("Creates", p.destination.to_string_lossy().into_owned()));
    lines
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_follow_the_core_rule() {
        assert!(valid_name("app"));
        assert!(valid_name("my-app_2"));
        assert!(!valid_name(""));
        assert!(!valid_name("2app"));
        assert!(!valid_name("my app"));
        assert!(!valid_name("../x"));
    }

    #[test]
    fn a_review_lists_program_arguments_variables_and_places() {
        let p = GeneratorPreview {
            template: "sorite.rust/project#cargo-binary".into(),
            name: "demo".into(),
            program: "/usr/bin/cargo".into(),
            args: vec!["new".into(), "--offline".into(), "demo".into()],
            env: vec![("CARGO_NET_OFFLINE".into(), "true".into())],
            working_folder: "/p/.demo-staging".into(),
            destination: "/p/demo".into(),
            disclosure: vec!["Nothing is downloaded.".into()],
            open: None,
        };
        let lines = preview_lines(&p);
        assert_eq!(lines[0], ("Program", "/usr/bin/cargo".into()));
        assert_eq!(lines[1], ("Arguments", "new --offline demo".into()));
        assert_eq!(lines[2], ("Variable", "CARGO_NET_OFFLINE=true".into()));
        assert_eq!(lines[3].0, "Runs in");
        assert_eq!(lines[4], ("Creates", "/p/demo".into()));
    }
}
