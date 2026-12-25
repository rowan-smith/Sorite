//! Application profiles.
//!
//! A profile is a small set of defaults applied to the *same* core: theme,
//! which language servers may start, resource policy, workspace exclusions
//! and extensions disabled by default. Profiles never restrict which files
//! can be opened or highlighted, so polyglot workspaces work under any
//! profile.

use std::fs;
use std::path::Path;
use std::time::Duration;

use ide_languages::lsp::ResourcePolicy;
use serde::Deserialize;

const GENERIC: &str = include_str!("builtin/profiles/generic.toml");
const RUST: &str = include_str!("builtin/profiles/rust.toml");

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Profile {
    pub id: String,
    pub name: String,
    #[serde(default)]
    pub description: String,
    /// Theme used when the user has not chosen one.
    pub theme: String,
    #[serde(default)]
    pub languages: LanguagePolicy,
    #[serde(default)]
    pub resources: Resources,
    #[serde(default)]
    pub workspace: WorkspaceDefaults,
    #[serde(default)]
    pub extensions: ExtensionDefaults,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LanguagePolicy {
    /// Language server ids that may start in trusted workspaces; `"*"`
    /// allows all known servers, an empty list disables semantic services.
    pub servers: Vec<String>,
}

impl Default for LanguagePolicy {
    fn default() -> Self {
        Self {
            servers: vec!["*".into()],
        }
    }
}

impl LanguagePolicy {
    pub fn allows(&self, server_id: &str) -> bool {
        self.servers.iter().any(|s| s == "*" || s == server_id)
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields, default)]
pub struct Resources {
    pub idle_grace_seconds: u64,
    pub max_running_services: usize,
    pub max_restarts: u32,
}

impl Default for Resources {
    fn default() -> Self {
        let policy = ResourcePolicy::default();
        Self {
            idle_grace_seconds: policy.idle_grace.as_secs(),
            max_running_services: policy.max_running,
            max_restarts: policy.max_restarts,
        }
    }
}

impl Resources {
    pub fn policy(&self) -> ResourcePolicy {
        ResourcePolicy {
            idle_grace: Duration::from_secs(self.idle_grace_seconds),
            max_running: self.max_running_services.max(1),
            max_restarts: self.max_restarts,
            ..ResourcePolicy::default()
        }
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct WorkspaceDefaults {
    /// Directory names hidden from the explorer in addition to the defaults.
    #[serde(default)]
    pub excluded_dirs: Vec<String>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ExtensionDefaults {
    /// Extension ids disabled unless the user enables them.
    #[serde(default)]
    pub disabled: Vec<String>,
    /// Extension profiles (P4-035) whose extensions are suggested in every
    /// workspace. Suggested only: nothing is turned on.
    #[serde(default)]
    pub suggest: Vec<String>,
}

#[derive(Debug, thiserror::Error)]
#[error("profile {source_name}: {message}")]
pub struct ProfileError {
    pub source_name: String,
    pub message: String,
}

impl Profile {
    pub fn parse(source_name: &str, text: &str) -> Result<Self, ProfileError> {
        toml::from_str(text).map_err(|err| ProfileError {
            source_name: source_name.to_owned(),
            message: err.to_string(),
        })
    }

    pub fn builtins() -> Vec<Profile> {
        [("generic.toml", GENERIC), ("rust.toml", RUST)]
            .into_iter()
            .map(|(name, text)| Self::parse(name, text).expect("built-in profiles are valid"))
            .collect()
    }

    /// Built-in profiles plus `*.toml` files from `dir`. A user profile with
    /// the id of a built-in replaces it. Invalid files are returned as
    /// errors alongside the usable profiles.
    pub fn load_all(dir: &Path) -> (Vec<Profile>, Vec<ProfileError>) {
        let mut profiles = Self::builtins();
        let mut errors = Vec::new();
        let Ok(entries) = fs::read_dir(dir) else {
            return (profiles, errors);
        };
        let mut paths: Vec<_> = entries
            .filter_map(Result::ok)
            .map(|e| e.path())
            .filter(|p| p.extension().is_some_and(|e| e == "toml"))
            .collect();
        paths.sort();
        for path in paths {
            let name = path.display().to_string();
            match fs::read_to_string(&path)
                .map_err(|e| ProfileError {
                    source_name: name.clone(),
                    message: e.to_string(),
                })
                .and_then(|text| Self::parse(&name, &text))
            {
                Ok(profile) => {
                    profiles.retain(|p| p.id != profile.id);
                    profiles.push(profile);
                }
                Err(err) => errors.push(err),
            }
        }
        (profiles, errors)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn builtins_parse_and_differ() {
        let profiles = Profile::builtins();
        let generic = profiles.iter().find(|p| p.id == "generic").unwrap();
        let rust = profiles.iter().find(|p| p.id == "rust").unwrap();
        assert!(generic.languages.allows("rust-analyzer"));
        assert!(rust.languages.allows("rust-analyzer"));
        // Profiles are defaults, not language gates (polyglot workspaces).
        assert!(rust.languages.allows("typescript-language-server"));
        assert!(rust.resources.idle_grace_seconds > generic.resources.idle_grace_seconds);
        assert!(rust.workspace.excluded_dirs.contains(&"target".to_owned()));
    }

    #[test]
    fn user_profiles_override_and_report_errors() {
        let dir = tempfile::tempdir().unwrap();
        fs::write(
            dir.path().join("generic.toml"),
            "id = \"generic\"\nname = \"Mine\"\ntheme = \"builtin.light\"\n[languages]\nservers = []\n",
        )
        .unwrap();
        fs::write(dir.path().join("broken.toml"), "id = 3").unwrap();
        let (profiles, errors) = Profile::load_all(dir.path());
        let generic = profiles.iter().find(|p| p.id == "generic").unwrap();
        assert_eq!(generic.name, "Mine");
        assert!(!generic.languages.allows("rust-analyzer"));
        assert_eq!(errors.len(), 1);
        assert_eq!(profiles.len(), 2);
    }

    #[test]
    fn resources_map_to_policy() {
        let resources = Resources {
            idle_grace_seconds: 5,
            max_running_services: 0,
            max_restarts: 1,
        };
        let policy = resources.policy();
        assert_eq!(policy.idle_grace, Duration::from_secs(5));
        assert_eq!(policy.max_running, 1, "at least one service may run");
    }
}
