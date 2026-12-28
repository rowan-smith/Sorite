//! What decides which code a build runs, and the form of a build an agent
//! may start (contract 3.45, ADR 0118).
//!
//! A build runs code before the program exists: build scripts, code
//! generators, compiler plugins, wrappers. The provider names the files and
//! programs that decide it, from bounded reads and without running a tool;
//! the host reads and compares them. Naming too much only asks the person
//! again; naming too little would let a build run something nobody saw, so
//! a provider that cannot tell refuses.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::sync::Arc;

use crate::provider::{Invocation, ProviderError};
use crate::task::{RawOutput, TaskPlan};

/// Files a definition may name; past it the provider refuses.
pub const MAX_DEFINITION_FILES: usize = 2_000;

/// What a piece of build-time code is, for the person who approves it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum BuildCodeKind {
    /// Runs before the package is compiled (Cargo's `build.rs`).
    Script,
    /// Loaded into the compiler (a procedural macro).
    CompilerPlugin,
    /// Runs in place of a tool, or around it (`rustc-wrapper`, a linker).
    Wrapper,
}

impl BuildCodeKind {
    pub fn label(self) -> &'static str {
        match self {
            BuildCodeKind::Script => "build script",
            BuildCodeKind::CompilerPlugin => "procedural macro",
            BuildCodeKind::Wrapper => "tool chosen by the configuration",
        }
    }
}

/// Code of the project, or named by its configuration, that a build runs.
#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct BuildCode {
    pub kind: BuildCodeKind,
    /// The package, or the setting that names it.
    pub name: String,
    pub path: PathBuf,
}

/// The files and programs that decide what a build runs.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct BuildDefinition {
    /// Their content counts: manifests, lock files, configuration, build
    /// scripts and whatever is compiled into build-time code.
    pub files: BTreeSet<PathBuf>,
    /// Those of `files` that the build tool reads for every build of the
    /// project, whichever program it makes: a change there is in the
    /// program (contract 3.54).
    pub settings: BTreeSet<PathBuf>,
    /// Programs the build starts, by role (`cargo`, `rustc`, `linker`).
    /// Their identity counts.
    pub programs: BTreeMap<String, PathBuf>,
    /// The build-time code known, for the approval. Dependencies that are
    /// downloaded can have more.
    pub code: BTreeSet<BuildCode>,
    /// Packages from elsewhere whose code the build may run, so far as the
    /// lock file says; `None` when it does not.
    pub external_packages: Option<usize>,
    /// Files that would count if they were there: one that appears between
    /// the last look and the start is noticed (contract 3.46).
    pub absent: BTreeSet<PathBuf>,
    /// Folders of the project's own packages that are compiled, wherever
    /// they lie: unsaved changes there would not be in the program
    /// (contract 3.46).
    pub folders: BTreeSet<PathBuf>,
    /// Beginnings of the names of variables the build tool and its scripts
    /// read. An agent's build gets no others of the person's.
    pub variables: &'static [&'static str],
}

/// A build an agent may start: one program, by a command in which the build
/// tool itself downloads nothing and leaves the lock file as it is.
#[derive(Debug)]
pub struct AgentBuild {
    pub plan: TaskPlan,
    /// The program it is to make, as the tool reports it
    /// ([`crate::task::BuildArtifact`]).
    pub target: String,
    pub kind: String,
    /// The program it is to make, below `output`.
    pub program: PathBuf,
    /// Where the build writes. One build at a time uses it.
    pub output: PathBuf,
    /// What the tool leaves there, for the host that compares it
    /// (contract 3.51).
    pub results: Arc<dyn BuildResults>,
    /// Folders the tool fills for the person's own builds. Other programs
    /// write there at any time, so the host does not compare them
    /// (contract 3.51).
    pub passed_over: BTreeSet<PathBuf>,
    pub definition: BuildDefinition,
}

/// What a build tool leaves in the folder an agent's builds write to
/// (contract 3.52). The host knows which files are there; only the provider
/// knows its tool's names. Reads files below `output`, never elsewhere,
/// changes none and runs nothing.
pub trait BuildResults: std::fmt::Debug + Send + Sync {
    /// The first of `files`, all that is in `output` after a build that
    /// began with an empty folder and ended without errors, which is not
    /// from a step of that build. `made` is what the tool said it made
    /// ([`crate::task::ParsedItem::Made`]). What the provider cannot tell
    /// counts as not explained.
    fn unexplained(&self, output: &Path, files: &[PathBuf], made: &[PathBuf]) -> Option<PathBuf>;

    /// Why nothing can be said about what such a build makes, whatever its
    /// files look like: the project has something take part that can hand
    /// over an earlier result (contract 3.53).
    fn doubt(&self) -> Option<String> {
        None
    }
}

/// A test run an agent may start, under the same terms.
#[derive(Debug)]
pub struct AgentTests {
    pub plan: TaskPlan,
    /// Whether the run builds what it tests, or runs the sources
    /// themselves. A run of programs built before says nothing about a
    /// change made since.
    pub builds: bool,
    pub definition: BuildDefinition,
}

/// Why a build tool ended without building, where it says so.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BuildBlocked {
    /// A dependency is not on this computer.
    DependenciesMissing,
    /// The lock file does not fit the manifests.
    LockFileOutdated,
}

/// The variables a build sees, for a provider that has to resolve what they
/// name. Values can be secret: they are never kept, shown or logged.
pub struct BuildVariables<'a>(pub &'a dyn Fn(&str) -> Option<String>);

impl BuildVariables<'_> {
    pub fn get(&self, name: &str) -> Option<String> {
        (self.0)(name).filter(|v| !v.is_empty())
    }
}

impl std::fmt::Debug for BuildVariables<'_> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("BuildVariables")
    }
}

/// What a program was built from ([`crate::provider::LanguageProvider::build_inputs`]).
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct BuildInputs {
    /// The files the build tool read, as it wrote them down.
    pub files: Vec<PathBuf>,
    /// Files that decide how it is built and that the build tool looks at
    /// itself: manifests, lock files, settings. Also the ones that do not
    /// exist and would count if they did.
    pub definition: Vec<PathBuf>,
    /// Those of them that the build surely read: the manifest nearest to
    /// each file (contract 3.55).
    pub manifests: Vec<PathBuf>,
}

/// Folders that hold a tool's own data or fetched packages, whatever the
/// project. `build`, `out` or `bin` are not among them: projects keep build
/// files in folders of these names, so the provider says which are output.
const SKIPPED: [&str; 9] = [
    ".git",
    ".gradle",
    ".hg",
    ".svn",
    ".tox",
    ".venv",
    "__pycache__",
    "node_modules",
    "venv",
];
/// Folders looked through for one definition.
const MAX_FOLDERS: usize = 20_000;

impl BuildDefinition {
    /// Name the files below `root` whose name `wanted` accepts, past the
    /// folders of packages and those `output` says are build output (asked
    /// with the folder above and the name). Links are not followed.
    pub fn add_below(
        &mut self,
        root: &Path,
        output: &dyn Fn(&Path, &str) -> bool,
        wanted: &dyn Fn(&str) -> bool,
    ) -> Result<(), ProviderError> {
        let mut waiting = vec![root.to_path_buf()];
        let mut seen = 0;
        while let Some(folder) = waiting.pop() {
            seen += 1;
            if seen > MAX_FOLDERS {
                return Err(ProviderError::Invalid(format!(
                    "the project has more than {MAX_FOLDERS} folders, so Sorite cannot tell what decides how it is built"
                )));
            }
            let entries = match std::fs::read_dir(&folder) {
                Ok(entries) => entries,
                Err(err) => {
                    return Err(ProviderError::Invalid(format!(
                        "{} cannot be read: {err}",
                        folder.display()
                    )));
                }
            };
            for entry in entries.flatten() {
                let name = entry.file_name();
                let name = name.to_string_lossy();
                let Ok(kind) = entry.file_type() else {
                    continue;
                };
                if kind.is_dir() {
                    if !SKIPPED.contains(&&*name) && !output(&folder, &name) {
                        waiting.push(entry.path());
                    }
                } else if wanted(&name) {
                    self.add(entry.path())?;
                }
            }
        }
        Ok(())
    }

    /// Name each of `names` that exists in `root` or a folder above it.
    pub fn add_above(&mut self, root: &Path, names: &[&str]) -> Result<(), ProviderError> {
        for folder in root.ancestors() {
            self.add_existing(folder, names)?;
        }
        Ok(())
    }

    /// Name each of `names` that exists in `folder`.
    pub fn add_existing(&mut self, folder: &Path, names: &[&str]) -> Result<(), ProviderError> {
        for name in names {
            let path = folder.join(name);
            if path.is_file() {
                self.add(path)?;
            } else if !path.exists() {
                self.absent.insert(path);
            }
        }
        Ok(())
    }

    /// Name one file.
    pub fn add(&mut self, path: PathBuf) -> Result<(), ProviderError> {
        self.files.insert(path);
        if self.files.len() > MAX_DEFINITION_FILES {
            return Err(ProviderError::Invalid(format!(
                "more than {MAX_DEFINITION_FILES} files decide how the project is built"
            )));
        }
        Ok(())
    }

    /// Name the program a plan starts, as `role`: a bare name is looked up
    /// on the `PATH` the build gets, a relative one in its folder.
    pub fn add_program(
        &mut self,
        role: &str,
        program: &Path,
        cwd: &Path,
        variables: &BuildVariables<'_>,
    ) {
        let found = if program.components().count() > 1 {
            let path: PathBuf = cwd.join(program).components().collect();
            path.is_file().then_some(path)
        } else {
            let endings: &[&str] = if cfg!(windows) {
                &["", ".exe", ".cmd", ".bat"]
            } else {
                &[""]
            };
            variables.get("PATH").and_then(|path| {
                std::env::split_paths(&path)
                    .filter(|dir| dir.is_absolute())
                    .flat_map(|dir| {
                        endings
                            .iter()
                            .map(move |e| dir.join(format!("{}{e}", program.display())))
                    })
                    .find(|p| p.is_file())
            })
        };
        if let Some(path) = found {
            self.programs.insert(role.to_owned(), path);
        }
    }
}

impl BuildVariables<'_> {
    /// The person's own folder.
    pub fn home(&self) -> Option<PathBuf> {
        self.get(if cfg!(windows) { "USERPROFILE" } else { "HOME" })
            .map(PathBuf::from)
            .filter(|p| p.is_absolute())
    }
}

/// The plan of a definition nobody asked to run anything of
/// ([`crate::provider::LanguageProvider::agent_tests`] without a request).
pub fn definition_plan(
    program: impl Into<PathBuf>,
    cwd: &Path,
    env: BTreeMap<String, String>,
) -> TaskPlan {
    TaskPlan {
        prepare: Vec::new(),
        invocation: Invocation {
            program: program.into(),
            args: Vec::new(),
            cwd: cwd.to_path_buf(),
            env,
        },
        parser: Box::new(RawOutput),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn files_are_found_below_and_above_and_not_in_build_output() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("a/project");
        for file in [
            "a/tool.toml",
            "a/project/tool.toml",
            "a/project/app/tool.toml",
            "a/project/app/other.txt",
            "a/project/build/tool.toml",
            "a/project/node_modules/x/tool.toml",
            "a/project/app/out/tool.toml",
        ] {
            let path = dir.path().join(file);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(path, "").unwrap();
        }
        let mut found = BuildDefinition::default();
        found
            .add_below(
                &root,
                &|above, n| n == "out" && above.ends_with("app"),
                &|n| n == "tool.toml",
            )
            .unwrap();
        assert_eq!(
            found.files,
            BTreeSet::from([
                root.join("tool.toml"),
                root.join("app/tool.toml"),
                root.join("build/tool.toml")
            ])
        );
        found.add_above(&root, &["tool.toml"]).unwrap();
        assert!(found.files.contains(&dir.path().join("a/tool.toml")));
        assert_eq!(found.files.len(), 4);
    }

    #[test]
    fn a_program_is_the_one_the_builds_own_path_leads_to() {
        let dir = tempfile::tempdir().unwrap();
        let name = if cfg!(windows) { "tool.exe" } else { "tool" };
        std::fs::write(dir.path().join(name), "").unwrap();
        let path = dir.path().to_string_lossy().into_owned();
        let look = |n: &str| (n == "PATH").then(|| path.clone());
        let mut found = BuildDefinition::default();
        let vars = BuildVariables(&look);
        found.add_program("tool", Path::new("tool"), dir.path(), &vars);
        found.add_program("none", Path::new("none"), dir.path(), &vars);
        assert_eq!(
            found.programs,
            BTreeMap::from([("tool".to_owned(), dir.path().join(name))])
        );
    }
}
