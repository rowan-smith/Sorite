//! Components of user interfaces (P4E-031, proposed ADR 0128): what a file
//! says about them, in one form for every framework.
//!
//! A [`ComponentReader`] reads one file at a time from its syntax and names
//! what it cannot know by itself ([`Reference`]). The host finds the files
//! that are meant and brings all together, so no framework has a resolver
//! or a window of its own. Everything here is **written** in the source.
//! What a program shows when it runs is another thing, and this contract
//! has no word for it on purpose.
//!
//! Nothing is run. Provisional until the owner accepts it.

use crate::frameworks::FileInput;

/// The version of this contract.
pub const VERSION: &str = "0.1";

/// Most of each kind that is kept of one file.
pub const MAX_PER_FILE: usize = 2_000;

/// Zero-based line and UTF-16 column.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Default)]
pub struct Spot {
    pub line: u32,
    pub character: u32,
}

/// Something by its name, as a file knows it.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Default)]
pub struct Reference {
    /// The module it comes from as written (`./Button`), or nothing when
    /// the file itself has it.
    pub module: Option<String>,
    /// Its name there. What a module gives without a name is `default`.
    pub name: String,
    /// A part of it that was asked for (`Item` of `<Menu.Item>`).
    pub part: Option<String>,
}

impl Reference {
    pub fn here(name: impl Into<String>) -> Self {
        Self {
            name: name.into(),
            ..Self::default()
        }
    }

    pub fn of(module: impl Into<String>, name: impl Into<String>) -> Self {
        Self {
            module: Some(module.into()),
            name: name.into(),
            part: None,
        }
    }
}

/// What can be given to a component.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Prop {
    pub name: String,
    /// Its type as written.
    pub ty: Option<String>,
    /// It can be left out. `None` when the source does not say.
    pub optional: Option<bool>,
    /// What it is when left out, as written.
    pub default: Option<String>,
    pub at: Spot,
}

/// Props that belong together: the ones written here and where more are.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Shape {
    pub props: Vec<Prop>,
    /// Shapes whose props belong to it too.
    pub also: Vec<Reference>,
    /// What more there is and cannot be read from syntax, as written
    /// (`Omit<Props, "a">`).
    pub unread: Vec<String>,
}

/// A shape with a name that others can use.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct NamedShape {
    pub name: String,
    pub shape: Shape,
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Component {
    pub name: String,
    pub at: Spot,
    /// What it is in the framework's words (`function`, `class`, `memo`).
    pub form: String,
    /// The type of its props as written, when it has a name.
    pub props_type: Option<String>,
    pub shape: Shape,
    /// What a prop is when left out, when that is not written with the
    /// prop: its name and the value as written.
    pub defaults: Vec<(String, String)>,
}

/// When something is shown, as far as the place where it is written tells.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Default)]
pub enum When {
    /// No condition is written around it. An earlier `return` can still
    /// leave it out.
    #[default]
    Plain,
    Conditional,
    /// Once for each of several.
    Repeated,
    /// It is given to something else, which shows it or does not.
    Handed,
}

/// One component is written inside another, or at the top of a file.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Use {
    /// Index into [`ComponentFile::components`]. Nothing for a use outside
    /// every component, where an application begins.
    pub by: Option<usize>,
    pub what: Reference,
    /// As written (`Menu.Item`).
    pub written: String,
    pub at: Spot,
    pub when: When,
    /// The names of the props that are given.
    pub given: Vec<String>,
    /// More is given that is not named (`{...props}`).
    pub spreads: bool,
    /// Only a name was given on. It counts when it is that of a component.
    pub maybe: bool,
}

/// State or another service of the framework that a component asks for.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Hook {
    /// Index into [`ComponentFile::components`].
    pub by: usize,
    /// As written (`useState`).
    pub name: String,
    /// What it is asked about: the context that is read.
    pub about: Option<Reference>,
    /// Where the hook itself is from, when the file says.
    pub from: Option<Reference>,
    pub at: Spot,
}

/// Another name for something. A [`Alias::of`] without a name is chosen
/// when the program runs.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Alias {
    pub name: String,
    pub of: Reference,
    /// What was done to it on the way (`lazy`, `connect(…)`).
    pub through: Option<String>,
}

/// Something with a name and a place: a context, a service.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Declared {
    pub name: String,
    pub at: Spot,
}

/// A path of the application that shows a component.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Route {
    pub path: String,
    pub of: Reference,
    pub at: Spot,
}

/// An example of a component that is written for looking at it.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Story {
    pub name: String,
    pub of: Reference,
    pub at: Spot,
}

/// What one file says.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct ComponentFile {
    /// It is there to try components out (a test, stories). What it uses is
    /// not used by the application.
    pub trial: bool,
    pub components: Vec<Component>,
    pub shapes: Vec<NamedShape>,
    pub uses: Vec<Use>,
    pub hooks: Vec<Hook>,
    pub contexts: Vec<Declared>,
    pub routes: Vec<Route>,
    pub stories: Vec<Story>,
    /// Other names that only the file itself knows.
    pub locals: Vec<Alias>,
    /// What others can ask the file for.
    pub exports: Vec<Alias>,
    /// Modules of which it gives on everything that has a name.
    pub stars: Vec<String>,
    /// What could not be read, in a sentence each.
    pub gaps: Vec<String>,
}

/// How the files of a folder name modules that are not beside them.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct ModuleNames {
    /// Names and where they lead from the settings' folder (`@/*` to
    /// `./src/*`). At most one `*` in each.
    pub paths: Vec<(String, Vec<String>)>,
    /// The folder that other names are looked for in.
    pub base: Option<String>,
    /// Another file of settings that fills in what this one does not say.
    pub extends: Option<String>,
    /// The folder itself can be asked for by this name, and then means one
    /// of these files.
    pub package: Option<(String, Vec<String>)>,
}

/// Reads components of one framework. Pure: the same input always gives the
/// same output.
pub trait ComponentReader: Send + Sync + std::fmt::Debug {
    /// Extensions that it reads (lower case, without the dot). The host
    /// also tries them for a module that is named without one.
    fn extensions(&self) -> &'static [&'static str];
    fn read(&self, input: &FileInput<'_>) -> ComponentFile;
    /// Exact names of the files that [`ComponentReader::module_names`]
    /// understands.
    fn settings_files(&self) -> &'static [&'static str] {
        &[]
    }
    fn module_names(&self, _file_name: &str, _text: &str) -> ModuleNames {
        ModuleNames::default()
    }
    /// What the framework calls that which a component asks for (`Hooks`).
    fn hooks_title(&self) -> &'static str {
        "Uses"
    }
}
