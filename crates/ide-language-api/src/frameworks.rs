//! Framework modules (P4-020, proposed ADR 0109): framework-aware facts
//! contributed through a language provider.
//!
//! A module says which framework it knows and which versions, decides
//! from a project's file and facts whether the project uses it, and reads
//! one source file at a time to report **facts**: endpoints, service
//! registrations, configuration bindings, launch profiles, entities, data
//! contexts, migrations, UI components. A fact can **link** to another
//! place: a handler, an implementation type, an options type, a table.
//! Links within the file carry a position; links to a type name are
//! resolved by the host across the project, and stay unresolved or
//! ambiguous rather than guessed.
//!
//! Every fact carries its [`Basis`]: whether it came from the compiler or
//! from the framework's conventions read from syntax. This contract has
//! no compiler-backed source yet (see ADR 0108), so modules report
//! [`Basis::Convention`] and the host labels those facts.
//!
//! Like relation providers ([`crate::relations`]), a module is pure: it
//! runs no process, reads no other file and executes nothing from the
//! workspace. The host runs it only for projects where it was detected,
//! on a worker, when the person asks.

use std::fmt;

use crate::injection::{InjectionRules, Wiring};
use crate::project_model::ProjectFacts;
pub use crate::relations::{DeclaredName, FileInput};

/// What a fact is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum FactKind {
    /// An HTTP endpoint: a route and its handler.
    Endpoint,
    /// A dependency-injection registration: a service and its
    /// implementation.
    Service,
    /// A place a service is injected (a constructor parameter, an
    /// injected field, an `inject()` call) and the type it asks for.
    Injection,
    /// A configuration section bound to a typed options class.
    ConfigBinding,
    /// A launch profile of the project.
    LaunchProfile,
    /// A persisted entity type.
    Entity,
    /// A data context (unit of work over entities).
    DataContext,
    /// A schema migration.
    Migration,
    /// A routable UI component or page.
    Component,
}

impl FactKind {
    pub const ALL: [FactKind; 9] = [
        Self::Endpoint,
        Self::Service,
        Self::Injection,
        Self::ConfigBinding,
        Self::LaunchProfile,
        Self::Entity,
        Self::DataContext,
        Self::Migration,
        Self::Component,
    ];

    /// The group heading in lists.
    pub fn label(self) -> &'static str {
        match self {
            Self::Endpoint => "Endpoints",
            Self::Service => "Services",
            Self::Injection => "Injection points",
            Self::ConfigBinding => "Configuration",
            Self::LaunchProfile => "Launch profiles",
            Self::Entity => "Entities",
            Self::DataContext => "Data contexts",
            Self::Migration => "Migrations",
            Self::Component => "Components",
        }
    }

    /// What a link of this kind leads to (`Go to handler`).
    pub fn link_label(self) -> &'static str {
        match self {
            Self::Endpoint => "handler",
            Self::Component => "component",
            Self::Service => "implementation",
            Self::Injection => "injected type",
            Self::ConfigBinding => "options type",
            Self::Entity => "entity class",
            Self::DataContext => "entity",
            Self::Migration => "migration",
            Self::LaunchProfile => "profile",
        }
    }
}

/// Where a fact comes from.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum Basis {
    /// Resolved by the compiler (symbols, types, constant values).
    Compiler,
    /// Read from syntax by the framework's conventions (attribute names,
    /// method names, file locations): names are not resolved, so a
    /// look-alike API matches too. Labelled in every list.
    #[default]
    Convention,
}

impl Basis {
    pub fn label(self) -> &'static str {
        match self {
            Self::Compiler => "compiler",
            Self::Convention => "by convention",
        }
    }
}

/// Where a fact's link leads.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FactLink {
    /// A place in the same file.
    Here {
        name: String,
        line: u32,
        character: u32,
    },
    /// A type declared in the project, by its simple name (generic
    /// arguments and namespace removed). The host resolves it from the
    /// project's declarations; several matches are ambiguous.
    Type { name: String },
    /// A method or function, by name, optionally of a type.
    Member { owner: Option<String>, name: String },
    /// Any declaration with this name (a function component, a constant
    /// holding one); types and functions are preferred.
    Symbol { name: String },
    /// Another file of the project, by its path relative to the project
    /// root with `/` separators (an imported single-file component). When
    /// no file has that path, it is read as a module specifier
    /// (`./orders.component`): the path with one of the module's
    /// extensions added, or an `index` file in that folder.
    File { path: String },
}

/// One fact, found in one file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FrameworkFact {
    pub kind: FactKind,
    /// What it is called in lists (`GET /orders/{id}`, `IOrders`).
    pub name: String,
    /// More about it (`Scoped`, `http://localhost:5000`, the handler).
    pub detail: String,
    /// Zero-based line and UTF-16 column of the fact.
    pub line: u32,
    pub character: u32,
    pub link: Option<FactLink>,
    pub basis: Basis,
    /// The module that reported it (`sorite.dotnet.aspnetcore`).
    pub module: &'static str,
    /// Which application or router the fact belongs to, when the module
    /// can tell (a file and the variable or chain it was read from):
    /// facts of different groups never conflict in [`FrameworkModule::inspect`].
    /// `None`: the project's one application.
    pub group: Option<String>,
    /// What it says about injection, for a service or an injection point.
    /// Contract 3.60.
    pub wiring: Option<Box<Wiring>>,
}

/// A problem a module finds across a project's facts.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FrameworkFinding {
    /// Stable rule name (`aspnetcore/duplicate-route`).
    pub rule: &'static str,
    pub message: String,
    /// Indexes into the facts given to [`FrameworkModule::inspect`].
    pub facts: Vec<usize>,
    pub basis: Basis,
}

/// What a module knows.
#[derive(Debug, Clone)]
pub struct FrameworkSpec {
    /// Stable id (`sorite.dotnet.aspnetcore`).
    pub id: &'static str,
    /// Shown name (`ASP.NET Core`).
    pub name: &'static str,
    /// Framework versions the module is written and tested for, as shown
    /// (`8`, `9`, `10`).
    pub versions: &'static [&'static str],
    pub kinds: &'static [FactKind],
    /// Extensions it reads (lower case, without the dot).
    pub extensions: &'static [&'static str],
    /// Exact file names it reads (`launchSettings.json`).
    pub file_names: &'static [&'static str],
    /// Build files detection reads when a project target names a folder
    /// rather than a file (`pom.xml`, `package.json`), first found wins.
    /// Empty when targets name the project file itself (.NET).
    pub project_files: &'static [&'static str],
    /// Rules [`FrameworkModule::inspect`] can report.
    pub rules: &'static [&'static str],
}

impl FrameworkSpec {
    /// Whether it reads the file at `rel`.
    pub fn reads(&self, rel: &str) -> bool {
        let name = rel.rsplit('/').next().unwrap_or(rel);
        if self.file_names.iter().any(|f| f.eq_ignore_ascii_case(name)) {
            return true;
        }
        name.rsplit_once('.')
            .is_some_and(|(_, ext)| self.extensions.iter().any(|e| e.eq_ignore_ascii_case(ext)))
    }
}

/// What detection reads: the project's own file (as written) and the
/// facts the project model holds for it.
#[derive(Debug)]
pub struct ProjectInput<'a> {
    /// The project file's name and text (`Shop.csproj`), when it has one
    /// that was read.
    pub file: Option<(&'a str, &'a str)>,
    /// Target frameworks as written (`net10.0`), when known.
    pub target_frameworks: &'a [String],
    pub facts: &'a ProjectFacts,
}

/// A framework found in a project.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Detected {
    /// The version used, when the project says (a package version, a
    /// target framework).
    pub version: Option<String>,
    /// Why (`Sdk="Microsoft.NET.Sdk.Web"`, `Microsoft.EntityFrameworkCore
    /// 10.0.0`).
    pub evidence: String,
    /// The evidence fits more than this framework (a web SDK project may
    /// or may not have components): the host shows the framework only
    /// when the module finds facts.
    pub needs_facts: bool,
}

/// How a fact is run ([`FrameworkModule::run`]).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FrameworkRun {
    /// The configuration's name (`flask --app shop run`).
    pub name: String,
    pub start: FrameworkStart,
    /// The folder it runs in, relative to the project; `None` is the
    /// project's own folder.
    pub folder: Option<String>,
}

/// What a [`FrameworkRun`] starts. It names something the language's
/// other providers already run, so it brings no command of its own.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FrameworkStart {
    /// A module of the project by name (`python -m <module>`).
    Module { module: String, args: Vec<String> },
    /// A launch profile of the project the fact was read in
    /// ([`crate::provider::LanguageProvider::launch_profile`]).
    LaunchProfile { profile: String },
    /// A task of the project, by its id.
    Task { id: String },
}

/// A framework module. Pure: the same input always gives the same output.
pub trait FrameworkModule: Send + Sync + fmt::Debug {
    fn spec(&self) -> &FrameworkSpec;
    /// Whether the project uses the framework.
    fn detect(&self, project: &ProjectInput<'_>) -> Option<Detected>;
    /// Facts of one file, at most [`MAX_FACTS_PER_FILE`] (the host drops
    /// the rest and says so).
    fn facts(&self, input: &FileInput<'_>, out: &mut Vec<FrameworkFact>);
    /// What running `fact` (one of this module's, read from the file at
    /// `rel`) means as a run configuration, when it can be run. Only a
    /// description: the host makes a configuration of it that the person
    /// sees, changes and saves; nothing runs. Contract 3.35.
    fn run(&self, _rel: &str, _fact: &FrameworkFact) -> Option<FrameworkRun> {
        None
    }
    /// How the framework brings registrations and questions together, for a
    /// module whose facts say them. Contract 3.60.
    fn injection(&self) -> Option<&'static InjectionRules> {
        None
    }
    /// Who reads the components of its user interfaces. Provisional
    /// ([`crate::components`]). Contract 3.64.
    fn components(&self) -> Option<&dyn crate::components::ComponentReader> {
        None
    }
    /// Whether it reads all parts of a project once one part uses the
    /// framework: the classes of a library are registered by the program
    /// that uses it. Contract 3.60.
    fn reads_whole_project(&self) -> bool {
        false
    }
    /// Problems across the project's facts of this module.
    fn inspect(&self, _facts: &[FrameworkFact]) -> Vec<FrameworkFinding> {
        Vec::new()
    }
}

/// Most facts kept for one file.
pub const MAX_FACTS_PER_FILE: usize = 2048;
/// Longest name or detail kept, in bytes.
pub const MAX_FACT_TEXT: usize = 512;

/// A package reference in `facts`' evaluated variants, or in the project
/// file as written: the version of the first package whose id is `id` or
/// starts with `prefix.` (`Microsoft.EntityFrameworkCore` matches
/// `Microsoft.EntityFrameworkCore.Sqlite`). `Some(None)` when referenced
/// without a version.
pub fn package_version(project: &ProjectInput<'_>, id: &str) -> Option<Option<String>> {
    let matches = |name: &str| {
        name.eq_ignore_ascii_case(id)
            || name
                .get(..id.len() + 1)
                .is_some_and(|p| p.eq_ignore_ascii_case(&format!("{id}.")))
    };
    for variant in &project.facts.variants {
        for package in &variant.packages {
            let (name, version) = match package.split_once('@') {
                Some((n, v)) => (n, Some(v.to_owned())),
                None => (package.as_str(), None),
            };
            if matches(name) {
                return Some(version);
            }
        }
    }
    let (_, text) = project.file?;
    let mut rest = text;
    while let Some(at) = rest.find("<PackageReference") {
        let tag = &rest[at..];
        let end = tag.find('>').unwrap_or(tag.len());
        let tag_text = &tag[..end];
        if let Some(name) = attribute(tag_text, "Include")
            && matches(name)
        {
            return Some(attribute(tag_text, "Version").map(str::to_owned));
        }
        rest = &tag[end.min(tag.len())..];
        if end == 0 {
            break;
        }
    }
    None
}

/// `import` (`./views/Orders.vue`, `../a`) resolved against the folder of
/// the file at `from` (both relative to the project root, `/`
/// separators). `None` for package imports (no leading `.`) and for paths
/// that leave the project.
pub fn relative_import(from: &str, import: &str) -> Option<String> {
    if !(import.starts_with("./") || import.starts_with("../")) {
        return None;
    }
    let mut parts: Vec<&str> = from.split('/').collect();
    parts.pop();
    for part in import.split('/') {
        match part {
            "" | "." => {}
            ".." => {
                parts.pop()?;
            }
            p => parts.push(p),
        }
    }
    Some(parts.join("/"))
}

/// The major version of a semver range as written in a manifest
/// (`^19.1.0`, `~5.0`, `>=4 <6`, `21.x`): the first number.
pub fn major_of(range: &str) -> Option<String> {
    let start = range.find(|c: char| c.is_ascii_digit())?;
    let digits: String = range[start..]
        .chars()
        .take_while(char::is_ascii_digit)
        .collect();
    (!digits.is_empty()).then_some(digits)
}

/// The value of `name="…"` in an XML start tag's text.
pub fn attribute<'a>(tag: &'a str, name: &str) -> Option<&'a str> {
    let mut rest = tag;
    while let Some(at) = rest.find(name) {
        let before_ok = rest[..at]
            .chars()
            .next_back()
            .is_none_or(|c| c.is_whitespace());
        let after = rest[at + name.len()..].trim_start();
        if before_ok && let Some(after) = after.strip_prefix('=') {
            let after = after.trim_start();
            let quote = after.chars().next()?;
            if quote == '"' || quote == '\'' {
                let value = &after[1..];
                return value.find(quote).map(|end| &value[..end]);
            }
        }
        rest = &rest[at + name.len()..];
    }
    None
}

/// Keep `s` within [`MAX_FACT_TEXT`] bytes, on a character boundary.
pub fn clip(s: &str) -> String {
    crate::relations::clip(s)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn imports_resolve_inside_the_project_only() {
        assert_eq!(
            relative_import("src/router/index.ts", "../views/Orders.vue").as_deref(),
            Some("src/views/Orders.vue")
        );
        assert_eq!(
            relative_import("src/main.ts", "./App.vue").as_deref(),
            Some("src/App.vue")
        );
        assert_eq!(relative_import("main.ts", "../outside.ts"), None);
        assert_eq!(relative_import("src/main.ts", "vue"), None);
        assert_eq!(major_of("^19.1.0").as_deref(), Some("19"));
        assert_eq!(major_of(">=4 <6").as_deref(), Some("4"));
        assert_eq!(major_of("latest"), None);
    }
    use crate::project_model::Variant;

    #[test]
    fn packages_come_from_variants_then_the_project_file() {
        let facts = ProjectFacts::default();
        let text = r#"<Project Sdk="Microsoft.NET.Sdk.Web">
  <ItemGroup>
    <PackageReference Include="Microsoft.EntityFrameworkCore.Sqlite" Version="9.0.1" />
  </ItemGroup>
</Project>"#;
        let input = ProjectInput {
            file: Some(("Shop.csproj", text)),
            target_frameworks: &[],
            facts: &facts,
        };
        assert_eq!(
            package_version(&input, "Microsoft.EntityFrameworkCore"),
            Some(Some("9.0.1".into()))
        );
        assert_eq!(package_version(&input, "Microsoft.EntityFramework"), None);
        let evaluated = ProjectFacts {
            variants: vec![Variant {
                name: "net10.0".into(),
                packages: vec!["Microsoft.EntityFrameworkCore@10.0.0".into()],
                ..Variant::default()
            }],
            ..ProjectFacts::default()
        };
        let input = ProjectInput {
            file: Some(("Shop.csproj", text)),
            target_frameworks: &[],
            facts: &evaluated,
        };
        assert_eq!(
            package_version(&input, "Microsoft.EntityFrameworkCore"),
            Some(Some("10.0.0".into()))
        );
    }

    #[test]
    fn attributes_are_read_by_whole_name() {
        assert_eq!(
            attribute(r#"<PackageReference Include="A" Version='1.2' "#, "Version"),
            Some("1.2")
        );
        assert_eq!(attribute(r#"<X VersionOverride="2" "#, "Version"), None);
    }

    #[test]
    fn specs_read_by_name_or_extension() {
        let spec = FrameworkSpec {
            id: "t",
            name: "T",
            versions: &["1"],
            kinds: &[FactKind::Endpoint],
            extensions: &["cs"],
            file_names: &["launchSettings.json"],
            project_files: &[],
            rules: &[],
        };
        assert!(spec.reads("src/Properties/launchSettings.json"));
        assert!(spec.reads("A.CS"));
        assert!(!spec.reads("appsettings.json"));
    }
}
