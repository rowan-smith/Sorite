//! Schema migrations of a data access framework (P4E-015, proposed
//! ADR 0127).
//!
//! **Provisional.** One provider implements this. It is settled only when
//! a second one exists and was compared with it; until then its version
//! stays 0.x and it can change.
//!
//! A [`MigrationProvider`] is pure: it reads the text of one file at a
//! time, says what the framework's own tool is to be called with, and
//! reads what that tool printed. The host finds the files, asks the
//! person, runs the tool, and shows what it changed. A provider never makes
//! a migration, a script or an order of its own.
//!
//! Two kinds of knowledge are kept apart. What is read from the source
//! ([`FileRead`]) needs nothing to run. What the tool says comes from
//! building and starting the project's own code.

use std::path::{Path, PathBuf};

use crate::provider::Invocation;

/// The version of this contract.
pub const MIGRATIONS_CONTRACT: ide_contracts::ContractVersion =
    ide_contracts::ContractVersion::new(0, 1);

/// Entities read from one model.
pub const MAX_ENTITIES: usize = 2_000;
/// Members (properties, keys, indexes, relations) of one entity.
pub const MAX_MEMBERS: usize = 1_000;
/// Steps read from one migration.
pub const MAX_STEPS: usize = 1_000;

/// What one source file says.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct FileRead {
    pub contexts: Vec<Context>,
    pub migrations: Vec<MigrationPart>,
    pub models: Vec<Model>,
    /// The contexts that a type in this file makes for the tool, so that
    /// the program does not have to be started for it.
    pub factories: Vec<String>,
}

impl FileRead {
    pub fn is_empty(&self) -> bool {
        self == &Self::default()
    }
}

/// A data context that the source declares.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Context {
    /// Its simple name.
    pub name: String,
    /// Its name with the namespace, which the tool takes.
    pub full_name: String,
    /// Zero-based.
    pub line: u32,
}

/// What one file says about a migration. A migration can be written in two
/// files: one with its steps and one with its id.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct MigrationPart {
    /// The type that holds it. Parts of one migration have the same.
    pub type_name: String,
    /// What orders it among the others.
    pub id: Option<String>,
    /// The context that it belongs to, by its simple name.
    pub context: Option<String>,
    /// Zero-based, of the type.
    pub line: u32,
    /// What it does when it is applied; `None` when this file does not say.
    pub steps: Option<Vec<Step>>,
}

/// What a step of a migration can do to data that is there.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Risk {
    /// Adds or renames.
    None,
    /// Can fail or cut values, as a changed type does.
    CanLose,
    /// Removes what is stored.
    Loses,
    /// Runs statements that are written by hand. They were not read.
    Unknown,
}

/// One step of a migration, as it is written.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Step {
    /// In words (`Add column Teas.Price`).
    pub text: String,
    pub risk: Risk,
    /// Zero-based.
    pub line: u32,
}

/// The model that the framework wrote down with the last migration. It is
/// what the tool computed then, not what the source says now.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Model {
    /// The context that it belongs to, by its simple name.
    pub context: String,
    /// The version of the framework that wrote it.
    pub written_by: Option<String>,
    pub entities: Vec<Entity>,
    /// Some of it was left out at a limit.
    pub truncated: bool,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Entity {
    /// With its namespace.
    pub name: String,
    pub line: u32,
    /// The entity that it inherits from.
    pub base: Option<String>,
    /// The entity that owns it, for one without an identity of its own.
    pub owner: Option<String>,
    /// Where it is stored (`shop.Teas`).
    pub table: Option<String>,
    /// It is read from a view.
    pub view: Option<String>,
    pub properties: Vec<Property>,
    /// The properties of the primary key.
    pub key: Vec<String>,
    /// Further keys.
    pub alternate_keys: Vec<Vec<String>>,
    pub indexes: Vec<Index>,
    pub relations: Vec<Relation>,
}

impl Entity {
    /// Its name without the namespace.
    pub fn short(&self) -> &str {
        short(&self.name)
    }
}

/// `name` without its namespace. The rest of a name after `#` tells two
/// owned entities of one type apart and stays.
pub fn short(name: &str) -> &str {
    let end = name.find(['#', '<']).unwrap_or(name.len());
    &name[name[..end].rfind('.').map_or(0, |i| i + 1)..]
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Property {
    pub name: String,
    /// The type in the language.
    pub type_name: String,
    /// The name of its column, when it is another one.
    pub column: Option<String>,
    /// The type in the database.
    pub column_type: Option<String>,
    pub required: bool,
    /// The database gives the value.
    pub generated: bool,
    pub max_length: Option<u32>,
    pub line: u32,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Index {
    pub properties: Vec<String>,
    pub name: Option<String>,
    pub unique: bool,
}

/// How many of each side there are.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Cardinality {
    OneToOne,
    ManyToOne,
}

/// A foreign key, seen from the entity that holds it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Relation {
    /// The entity that it leads to, with its namespace.
    pub to: String,
    pub cardinality: Cardinality,
    /// The property that leads there.
    pub navigation: Option<String>,
    /// The property that leads back.
    pub back: Option<String>,
    /// The properties that hold the key.
    pub foreign_key: Vec<String>,
    pub required: bool,
    /// What happens to this one when the other is deleted.
    pub on_delete: Option<String>,
    pub line: u32,
}

/// What a person can have the tool do. None of these changes a database.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Operation {
    /// Write a migration for what changed since the last one.
    Add { name: String },
    /// Take the last migration out of the source again.
    Remove,
    /// Has the model changed since the last migration?
    Pending,
    /// The statements between two migrations; `None` is the beginning or
    /// the last one.
    Script {
        from: Option<String>,
        to: Option<String>,
        /// For a database whose state is not known.
        any_state: bool,
    },
    /// A program that applies the migrations somewhere else. `to` is the
    /// file, which is replaced.
    Bundle { to: PathBuf },
    /// What the program sets its context up with.
    Describe,
}

impl Operation {
    /// Whether it writes source files, which are shown before they are
    /// kept.
    pub fn changes_source(&self) -> bool {
        matches!(self, Self::Add { .. } | Self::Remove)
    }
}

/// Where the framework's tool is, as the files of the workspace and of the
/// person say. Nothing was started to find out.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Tool {
    pub version: Option<String>,
    /// The file that asks for it, for a tool of the project.
    pub manifest: Option<PathBuf>,
    /// The folder of a tool of the person, which has to be on the path.
    pub folder: Option<PathBuf>,
}

/// What an operation is done with.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Target {
    /// The project file that holds the migrations.
    pub project: PathBuf,
    /// The project file of the program that sets the context up.
    pub startup: PathBuf,
    /// The context, with its namespace.
    pub context: String,
    /// The target framework, when the program has several.
    pub framework: Option<String>,
    /// The name of the environment that the program is told.
    pub environment: Option<String>,
    /// The version of the framework, when it is known.
    pub version: Option<String>,
    pub tool: Tool,
}

/// What is to be run for an operation, for the person to read first.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Plan {
    /// Run after each other; the last one answers.
    pub steps: Vec<Invocation>,
    /// Whose code runs (`the build and the startup code of App`).
    pub runs: String,
    /// It can fetch packages that are not on this computer.
    pub network: bool,
    /// It asks the project's own database something. It changes nothing
    /// there.
    pub reads_database: bool,
    /// What else there is to know before.
    pub notes: Vec<String>,
}

/// What the last step said.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Answer {
    /// It did what it was asked.
    Done,
    /// The model changed since the last migration, or not.
    Pending(bool),
    /// Statements of the database.
    Script(String),
    /// What the context is set up with, as pairs.
    Described(Vec<(String, String)>),
}

/// What a tool printed.
#[derive(Debug, Clone, Copy)]
pub struct Printed<'a> {
    pub out: &'a str,
    pub err: &'a [String],
    pub success: bool,
}

/// Migrations of one framework.
pub trait MigrationProvider: Send + Sync {
    /// The framework module that finds its projects
    /// ([`crate::frameworks::FrameworkSpec::id`]).
    fn framework(&self) -> &'static str;

    /// What the framework is called.
    fn name(&self) -> &'static str;

    /// How its source files end (`cs`).
    fn extension(&self) -> &'static str;

    /// Whether a file can say anything, by its text. Cheap: every source
    /// file of the projects is asked.
    fn can_say(&self, text: &str) -> bool;

    /// What a file says.
    fn read(&self, text: &str) -> FileRead;

    /// The name that the tool gives an operation with [`Target::context`];
    /// `Err` with the reason when a name cannot be used.
    ///
    /// # Errors
    ///
    /// Why a migration cannot be called `name`.
    fn check_name(&self, name: &str) -> Result<(), String>;

    /// The tool, from the files of `folders` (the project's own and those
    /// above it, the nearest first) and from the person's `home`.
    fn tool(&self, folders: &[PathBuf], home: Option<&Path>) -> Option<Tool>;

    /// How a person installs the tool, when there is none.
    fn install(&self) -> &'static str;

    /// What is to be run.
    ///
    /// # Errors
    ///
    /// Why it cannot be done with this target (`needs version 8`).
    fn plan(&self, target: &Target, operation: &Operation) -> Result<Plan, String>;

    /// Names of files above the projects that change how they are built.
    /// A copy of the projects gets them too.
    fn outer_files(&self) -> &'static [&'static str];

    /// Folders that a copy of the projects does not need.
    fn skipped_folders(&self) -> &'static [&'static str];

    /// What the tool said.
    ///
    /// # Errors
    ///
    /// Why it did not do it, in the tool's words.
    fn answer(&self, operation: &Operation, printed: &Printed<'_>) -> Result<Answer, String>;
}

#[cfg(test)]
mod tests {
    use super::short;

    #[test]
    fn a_short_name_has_no_namespace() {
        assert_eq!(short("Shop.Data.Tea"), "Tea");
        assert_eq!(short("TagTea"), "TagTea");
        assert_eq!(short("Shop.Tea.Origin#Place"), "Origin#Place");
        assert_eq!(short("Shop.Page<Shop.Tea>"), "Page<Shop.Tea>");
    }
}
