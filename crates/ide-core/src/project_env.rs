//! Environment variables a person sets for one project (P4-037).
//!
//! They reach what is started *for* the project: its tasks, tests, runs,
//! debug launches and profiles. A run configuration's own variable of the
//! same name wins. They are the person's alone: kept in the private run
//! configuration file, never read from the folder (a `.env` file is not
//! opened, not even for its names). A secret is kept in the credential
//! store and read only when something starts.

use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::run_sessions::MASK;
use crate::runconfig::{EnvEntry, EnvEntryValue};
use crate::session::Ide;
use crate::tasks::EnvOverride;

/// Projects of one workspace with variables of their own.
pub(crate) const MAX_PROJECTS: usize = 256;

/// One project's variables, as kept.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ProjectEnv {
    /// The open folder that holds the project.
    pub folder: PathBuf,
    /// The project's id within that folder.
    pub id: String,
    pub env: Vec<EnvEntry>,
}

/// Where a variable of the preview comes from.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EnvSource {
    /// The tools chosen for the project.
    Tools,
    /// Set by the person for this project.
    Project,
}

/// A variable as the preview shows it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PreviewVariable {
    pub name: String,
    /// The value; a secret is masked.
    pub shown: String,
    pub source: EnvSource,
    /// The credential store has no value for this secret: nothing of the
    /// project starts until it has.
    pub missing: bool,
}

/// Whether two names are the same variable on this system.
pub(crate) fn same_name(a: &str, b: &str) -> bool {
    if cfg!(windows) {
        a.eq_ignore_ascii_case(b)
    } else {
        a == b
    }
}

/// Why `env` cannot be a project's variables.
pub(crate) fn check(env: &[EnvEntry]) -> Result<(), String> {
    if let Some(issue) = crate::runconfig::env_error(env) {
        return Err(issue);
    }
    for (i, entry) in env.iter().enumerate() {
        if entry.name.eq_ignore_ascii_case("PATH") {
            return Err(
                "PATH is built from the tools chosen for the project; choose them there, or set \
                 PATH in one run configuration"
                    .into(),
            );
        }
        if env[..i].iter().any(|e| same_name(&e.name, &entry.name)) {
            return Err(format!("{} is set twice", entry.name));
        }
    }
    Ok(())
}

impl Ide {
    /// The folder and the id within it that `project`'s variables are
    /// kept under.
    fn project_env_key(&self, project: &str) -> Option<(PathBuf, String)> {
        let root = self.project(project)?.root.clone();
        let folder = self.owner_root(&root)?.root().to_path_buf();
        Some((folder, crate::roots::local_project_id(project).to_owned()))
    }

    /// The variables the person set for `project`.
    pub fn project_environment(&self, project: &str) -> &[EnvEntry] {
        let Some((folder, id)) = self.project_env_key(project) else {
            return &[];
        };
        self.run_configs.project_env(&folder, &id)
    }

    /// Whether `env` can be a project's variables, or why not.
    pub fn check_project_environment(&self, env: &[EnvEntry]) -> Result<(), String> {
        check(env)
    }

    /// Replace the variables of `project`; an empty list removes them.
    /// What already runs keeps the ones it started with.
    pub fn set_project_environment(
        &mut self,
        project: &str,
        env: Vec<EnvEntry>,
    ) -> Result<(), String> {
        check(&env)?;
        let (folder, id) = self
            .project_env_key(project)
            .ok_or_else(|| format!("unknown project `{project}`"))?;
        self.store_project_env(ProjectEnv { folder, id, env })
    }

    /// The name a secret variable of `project` is stored under. Secrets
    /// are kept per computer, so two projects with a variable of the same
    /// name must not share one.
    pub fn project_secret_name(&self, project: &str, variable: &str) -> String {
        use std::hash::{Hash, Hasher};
        let mut h = std::collections::hash_map::DefaultHasher::new();
        self.project_env_key(project).hash(&mut h);
        variable.hash(&mut h);
        let readable: String = variable
            .chars()
            .filter(|c| c.is_ascii_alphanumeric() || *c == '_')
            .take(32)
            .collect();
        format!("project-{:016x}-{readable}", h.finish())
    }

    /// What is started for `project` gets besides the environment Sorite
    /// itself has: the folders of its tools in front of `PATH`, their home
    /// variables, and the person's variables. Nothing runs, and no secret
    /// is read.
    pub fn project_environment_preview(&self, project: &str) -> Vec<PreviewVariable> {
        let Some(descriptor) = self.project(project) else {
            return Vec::new();
        };
        let set = self.project_environment(project);
        let tools = self.task_environment(Some(descriptor));
        let mut out = Vec::new();
        let mut tool = |name: &str, shown: String| {
            out.push(PreviewVariable {
                name: name.to_owned(),
                shown,
                source: EnvSource::Tools,
                missing: false,
            });
        };
        if !tools.tool_dirs.is_empty() {
            let dirs: Vec<String> = (tools.tool_dirs.iter())
                .map(|(_, d)| d.display().to_string())
                .collect();
            tool("PATH", format!("{}, then the usual ones", dirs.join(", ")));
        }
        for (name, home) in &tools.homes {
            if !set.iter().any(|e| same_name(&e.name, name)) {
                tool(name, home.display().to_string());
            }
        }
        let known = self.run_secret_names();
        out.extend(set.iter().map(|e| {
            let (shown, missing) = match &e.value {
                EnvEntryValue::Value(v) => (v.clone(), false),
                EnvEntryValue::Secret(name) => (MASK.to_owned(), !known.contains(name)),
            };
            PreviewVariable {
                name: e.name.clone(),
                shown,
                source: EnvSource::Project,
                missing,
            }
        }));
        out
    }

    /// Add the variables of `project` that `env` does not set itself.
    /// Secrets are read now; one without a value is an error.
    pub(crate) fn add_project_env(
        &self,
        project: Option<&str>,
        env: &mut Vec<EnvOverride>,
    ) -> Result<(), String> {
        let Some(project) = project else {
            return Ok(());
        };
        for entry in self.project_environment(project) {
            if env.iter().any(|e| same_name(&e.name, &entry.name)) {
                continue;
            }
            let resolved = self
                .env_override(entry)
                .map_err(|e| format!("{} of this project: {e}", entry.name))?;
            env.push(resolved);
        }
        Ok(())
    }

    /// [`Ide::add_project_env`] for a debug launch.
    pub(crate) fn add_project_env_to_launch(
        &self,
        project: Option<&str>,
        options: &mut crate::debug::LaunchOptions,
    ) -> Result<(), String> {
        let mut env = Vec::new();
        self.add_project_env(project, &mut env)?;
        for var in env {
            if options.env.keys().any(|n| same_name(n, &var.name)) {
                continue;
            }
            if var.secret {
                options.secret_values.push(var.value.clone());
            }
            options.project_env.push(var.name.clone());
            options.env.insert(var.name, var.value);
        }
        Ok(())
    }
}

/// The variables kept for the project `id` of `folder`.
pub(crate) fn of<'a>(kept: &'a [ProjectEnv], folder: &Path, id: &str) -> &'a [EnvEntry] {
    kept.iter()
        .find(|p| p.folder == folder && p.id == id)
        .map_or(&[], |p| &p.env)
}
