//! User configuration: where it lives and what it contains.
//!
//! Configuration is read from the user's config directory only. A workspace
//! cannot change IDE settings, enable extensions, or point the AI provider
//! elsewhere: those are user decisions.

use std::collections::BTreeSet;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

/// Environment variable overriding the configuration directory (tests,
/// portable installs, benchmarks).
pub const CONFIG_DIR_ENV: &str = "AXIOM_CONFIG_DIR";

#[derive(Debug, thiserror::Error)]
pub enum ConfigError {
    #[error("could not read {path}: {source}")]
    Read { path: PathBuf, source: io::Error },
    #[error("could not write {path}: {source}")]
    Write { path: PathBuf, source: io::Error },
    #[error("{path} is invalid: {message}")]
    Parse { path: PathBuf, message: String },
}

/// Locations of user configuration files.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ConfigPaths {
    pub dir: PathBuf,
}

impl ConfigPaths {
    /// `$AXIOM_CONFIG_DIR`, else the platform config dir + `axiom`, else a
    /// relative `.axiom-config` as a last resort.
    pub fn discover() -> Self {
        let dir = std::env::var_os(CONFIG_DIR_ENV)
            .map(PathBuf::from)
            .or_else(|| dirs::config_dir().map(|d| d.join("axiom")))
            .unwrap_or_else(|| PathBuf::from(".axiom-config"));
        Self { dir }
    }

    pub fn at(dir: impl Into<PathBuf>) -> Self {
        Self { dir: dir.into() }
    }

    pub fn settings(&self) -> PathBuf {
        self.dir.join("settings.toml")
    }

    pub fn trust(&self) -> PathBuf {
        self.dir.join("trust.toml")
    }

    pub fn extensions(&self) -> PathBuf {
        self.dir.join("extensions")
    }

    pub fn profiles(&self) -> PathBuf {
        self.dir.join("profiles")
    }
}

/// `[ai]` section. The API key itself is never stored here.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AiSettings {
    pub base_url: String,
    pub model: String,
    #[serde(default)]
    pub api_key_env: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields, default)]
pub struct Settings {
    /// Active profile id.
    pub profile: String,
    /// Theme id chosen by the user; `None` uses the profile default.
    pub theme: Option<String>,
    pub font_size: f32,
    pub disabled_extensions: BTreeSet<String>,
    pub ai: Option<AiSettings>,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            profile: "generic".into(),
            theme: None,
            font_size: 14.0,
            disabled_extensions: BTreeSet::new(),
            ai: None,
        }
    }
}

impl Settings {
    /// Load settings; a missing file yields defaults.
    pub fn load(path: &Path) -> Result<Self, ConfigError> {
        match fs::read_to_string(path) {
            Ok(text) => toml::from_str(&text).map_err(|err| ConfigError::Parse {
                path: path.to_path_buf(),
                message: err.to_string(),
            }),
            Err(err) if err.kind() == io::ErrorKind::NotFound => Ok(Self::default()),
            Err(source) => Err(ConfigError::Read {
                path: path.to_path_buf(),
                source,
            }),
        }
    }

    pub fn save(&self, path: &Path) -> Result<(), ConfigError> {
        let text = toml::to_string_pretty(self).map_err(|err| ConfigError::Parse {
            path: path.to_path_buf(),
            message: err.to_string(),
        })?;
        write_config_file(path, &text)
    }
}

pub(crate) fn write_config_file(path: &Path, text: &str) -> Result<(), ConfigError> {
    let write = || -> io::Result<()> {
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent)?;
        }
        let tmp = path.with_extension("toml.tmp");
        fs::write(&tmp, text)?;
        fs::rename(&tmp, path)
    };
    write().map_err(|source| ConfigError::Write {
        path: path.to_path_buf(),
        source,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn missing_file_gives_defaults_and_round_trips() {
        let dir = tempfile::tempdir().unwrap();
        let paths = ConfigPaths::at(dir.path().join("cfg"));
        let mut settings = Settings::load(&paths.settings()).unwrap();
        assert_eq!(settings, Settings::default());
        settings.theme = Some("builtin.light".into());
        settings.disabled_extensions.insert("a.b".into());
        settings.ai = Some(AiSettings {
            base_url: "http://localhost:11434/v1".into(),
            model: "llama".into(),
            api_key_env: None,
        });
        settings.save(&paths.settings()).unwrap();
        assert_eq!(Settings::load(&paths.settings()).unwrap(), settings);
    }

    #[test]
    fn invalid_settings_report_the_path() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("settings.toml");
        fs::write(&path, "font_size = \"big\"").unwrap();
        let err = Settings::load(&path).unwrap_err();
        assert!(err.to_string().contains("settings.toml"), "{err}");
        fs::write(&path, "api_key = \"x\"").unwrap();
        assert!(
            Settings::load(&path).is_err(),
            "unknown keys such as raw API keys are rejected"
        );
    }
}
