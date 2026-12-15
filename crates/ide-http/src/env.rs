//! Environments: named sets of values for `{{variables}}`, from providers
//! admitted by contract id and version (ADR 0051).
//!
//! The first-party provider ([`EnvFiles`]) reads the files common HTTP
//! client tools use, at the root of each open folder:
//!
//! - `http-client.env.json`: shared values, usually committed;
//! - `http-client.private.env.json`: private values, usually ignored by
//!   version control. Every value from it is a **secret**: it is masked
//!   wherever a request or response is shown or kept.
//!
//! Both are a JSON object of environments, each an object of names and
//! values; an environment named `$shared` gives values to every other one.
//! The private file is read only when the host says so (a trusted
//! folder).

use std::fmt;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use ide_contracts::{
    AccessClass, ContractError, ContractId, ContractVersion, ExecutionTarget, Origin,
    ProviderHeader, QualifiedId, Sensitivity,
};

/// The environment provider contract.
pub const CONTRACT_ID: &str = "sorite.http.environments";
/// Version of [`EnvironmentProvider`] this build implements.
pub const CONTRACT_VERSION: ContractVersion = ContractVersion::new(1, 0);
/// The extension part of built-in provider ids (`sorite.http/env-files`).
pub const BUILT_IN_EXTENSION: &str = "sorite.http";
/// Listing environments reads workspace files, private values included:
/// a content query.
pub const ENVIRONMENTS_ACCESS: AccessClass = AccessClass::Query(Sensitivity::Content);

/// Environments one provider may give.
pub const MAX_ENVIRONMENTS: usize = 64;
/// Values in one environment.
pub const MAX_VALUES: usize = 1000;
/// Largest environment file read, in bytes.
pub const MAX_ENV_FILE_BYTES: u64 = 1024 * 1024;
/// The environment whose values every other one shares.
pub const SHARED: &str = "$shared";

/// One value.
#[derive(Clone, PartialEq, Eq)]
pub struct Variable {
    pub name: String,
    pub value: String,
    /// From a private source: masked wherever shown or kept.
    pub secret: bool,
}

impl fmt::Debug for Variable {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let value = if self.secret {
            crate::MASK
        } else {
            &self.value
        };
        f.debug_struct("Variable")
            .field("name", &self.name)
            .field("value", &value)
            .field("secret", &self.secret)
            .finish()
    }
}

/// A named set of values.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Environment {
    pub name: String,
    pub variables: Vec<Variable>,
    /// The providers that gave values (qualified ids).
    pub providers: Vec<String>,
}

impl Environment {
    pub fn get(&self, name: &str) -> Option<&Variable> {
        self.variables.iter().find(|v| v.name == name)
    }
}

/// What a provider is asked for.
#[derive(Debug, Clone)]
pub struct EnvironmentQuery<'a> {
    /// An open folder.
    pub root: &'a Path,
    /// Whether private values may be read (the folder is trusted).
    pub include_private: bool,
}

/// Supplies environments. Every method is [`ENVIRONMENTS_ACCESS`]; none
/// writes, runs or sends anything.
pub trait EnvironmentProvider: Send + Sync + fmt::Debug {
    /// Local id (`env-files`); the registry qualifies it with its origin.
    fn id(&self) -> &str;
    fn label(&self) -> &str;
    fn contract_version(&self) -> ContractVersion {
        CONTRACT_VERSION
    }
    /// The environments of `query.root`; values of a private source are
    /// marked secret, and none is returned unless `include_private`.
    fn environments(&self, query: &EnvironmentQuery<'_>) -> Result<Vec<Environment>, String>;
}

/// A provider offered for registration.
#[derive(Debug, Clone)]
pub struct Registration {
    pub provider: Arc<dyn EnvironmentProvider>,
    pub origin: Origin,
}

impl Registration {
    pub fn built_in(provider: Arc<dyn EnvironmentProvider>) -> Self {
        Self {
            provider,
            origin: Origin::BuiltIn,
        }
    }
}

/// A provider that was not admitted, and why.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Refusal {
    pub provider: String,
    pub reason: String,
}

/// Admitted providers in registration order; for a value both give, the
/// earlier one wins.
#[derive(Debug, Clone, Default)]
pub struct Registry {
    providers: Vec<(ProviderHeader, Arc<dyn EnvironmentProvider>)>,
    refused: Vec<Refusal>,
}

fn header(registration: &Registration) -> Result<ProviderHeader, ContractError> {
    let owner = match &registration.origin {
        Origin::BuiltIn => BUILT_IN_EXTENSION.to_owned(),
        Origin::Extension { id } => id.to_string(),
        Origin::External { adapter, .. } => adapter.extension().to_owned(),
        other => {
            return Err(ContractError::Invalid {
                what: "origin".into(),
                reason: format!("unknown provider origin {other:?}"),
            });
        }
    };
    let header = ProviderHeader {
        id: QualifiedId::parse(&format!("{owner}/{}", registration.provider.id()))?,
        contract: ContractId::parse(CONTRACT_ID)?,
        version: registration.provider.contract_version(),
        origin: registration.origin.clone(),
        target: ExecutionTarget::Local,
    };
    header.admit(&ContractId::parse(CONTRACT_ID)?, CONTRACT_VERSION)?;
    Ok(header)
}

impl Registry {
    /// The registry with the first-party provider.
    pub fn with_built_ins() -> Self {
        let mut registry = Self::default();
        registry.register(Registration::built_in(Arc::new(EnvFiles)));
        registry
    }

    /// Admit one provider; a duplicate id or an unsupported contract
    /// version is refused and recorded.
    pub fn register(&mut self, registration: Registration) -> bool {
        let label = registration.provider.label().to_owned();
        match header(&registration) {
            Err(error) => {
                let reason = match &error {
                    ContractError::Version { offered, .. } => format!(
                        "{label} needs HTTP environment contract version {offered}; this build implements {CONTRACT_VERSION}"
                    ),
                    e => format!("{label} has an invalid id: {e}"),
                };
                self.refused.push(Refusal {
                    provider: registration.provider.id().to_owned(),
                    reason,
                });
                false
            }
            Ok(header) if self.providers.iter().any(|(h, _)| h.id == header.id) => {
                self.refused.push(Refusal {
                    provider: header.id.to_string(),
                    reason: format!("another provider already has the id `{}`", header.id),
                });
                false
            }
            Ok(header) => {
                self.providers.push((header, registration.provider));
                true
            }
        }
    }

    /// Remove every provider of `origin` (an extension disabled).
    pub fn unregister_origin(&mut self, origin: &Origin) -> usize {
        let before = self.providers.len();
        self.providers.retain(|(h, _)| &h.origin != origin);
        before - self.providers.len()
    }

    pub fn headers(&self) -> impl Iterator<Item = &ProviderHeader> {
        self.providers.iter().map(|(h, _)| h)
    }

    pub fn refused(&self) -> &[Refusal] {
        &self.refused
    }

    /// Every provider's environments for `query`, merged by name (the
    /// earlier provider wins a value both give), sorted by name, with the
    /// errors of providers that failed.
    pub fn environments(&self, query: &EnvironmentQuery<'_>) -> (Vec<Environment>, Vec<String>) {
        let mut merged: Vec<Environment> = Vec::new();
        let mut errors = Vec::new();
        for (header, provider) in &self.providers {
            let found = match provider.environments(query) {
                Ok(found) => found,
                Err(e) => {
                    errors.push(format!("{}: {e}", provider.label()));
                    continue;
                }
            };
            for mut env in found.into_iter().take(MAX_ENVIRONMENTS) {
                if !query.include_private {
                    env.variables.retain(|v| !v.secret);
                }
                env.variables.truncate(MAX_VALUES);
                let id = header.id.to_string();
                match merged.iter_mut().find(|e| e.name == env.name) {
                    Some(into) => {
                        for v in env.variables {
                            if into.get(&v.name).is_none() && into.variables.len() < MAX_VALUES {
                                into.variables.push(v);
                            }
                        }
                        if !into.providers.contains(&id) {
                            into.providers.push(id);
                        }
                    }
                    None => {
                        env.providers = vec![id];
                        merged.push(env);
                    }
                }
            }
        }
        merged.sort_by(|a, b| a.name.cmp(&b.name));
        (merged, errors)
    }
}

/// The shared and private environment files at a folder's root.
#[derive(Debug, Default)]
pub struct EnvFiles;

/// Shared values, usually committed.
pub const SHARED_FILE: &str = "http-client.env.json";
/// Private values (secrets), usually ignored by version control.
pub const PRIVATE_FILE: &str = "http-client.private.env.json";

/// The environment files of `root`, shared first.
pub fn env_files(root: &Path) -> [PathBuf; 2] {
    [root.join(SHARED_FILE), root.join(PRIVATE_FILE)]
}

fn read_file(path: &Path, secret: bool, into: &mut Vec<Environment>) -> Result<(), String> {
    let meta = match std::fs::metadata(path) {
        Ok(meta) => meta,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(()),
        Err(e) => return Err(format!("{}: {e}", path.display())),
    };
    if meta.len() > MAX_ENV_FILE_BYTES {
        return Err(format!(
            "{} is larger than {} KiB",
            path.display(),
            MAX_ENV_FILE_BYTES / 1024
        ));
    }
    let text = std::fs::read_to_string(path).map_err(|e| format!("{}: {e}", path.display()))?;
    let json: serde_json::Value = serde_json::from_str(&text)
        // The error names a line and column, never a value.
        .map_err(|e| {
            format!(
                "{} is not valid JSON (line {}, column {})",
                path.display(),
                e.line(),
                e.column()
            )
        })?;
    let serde_json::Value::Object(envs) = json else {
        return Err(format!(
            "{} must be an object of environments",
            path.display()
        ));
    };
    for (name, values) in envs {
        let serde_json::Value::Object(values) = values else {
            continue;
        };
        let env = match into.iter_mut().position(|e| e.name == name) {
            Some(i) => &mut into[i],
            None => {
                if into.len() > MAX_ENVIRONMENTS {
                    continue;
                }
                into.push(Environment {
                    name: name.clone(),
                    variables: Vec::new(),
                    providers: Vec::new(),
                });
                into.last_mut().expect("just pushed")
            }
        };
        for (key, value) in values {
            let value = match value {
                serde_json::Value::String(s) => s,
                serde_json::Value::Number(n) => n.to_string(),
                serde_json::Value::Bool(b) => b.to_string(),
                // Objects, arrays and null are not values of a template.
                _ => continue,
            };
            if env.variables.len() >= MAX_VALUES {
                break;
            }
            // A private value replaces a shared one of the same name.
            env.variables.retain(|v| v.name != key);
            env.variables.push(Variable {
                name: key,
                value,
                secret,
            });
        }
    }
    Ok(())
}

impl EnvironmentProvider for EnvFiles {
    fn id(&self) -> &str {
        "env-files"
    }

    fn label(&self) -> &str {
        "HTTP environment files"
    }

    fn environments(&self, query: &EnvironmentQuery<'_>) -> Result<Vec<Environment>, String> {
        let [shared, private] = env_files(query.root);
        let mut envs = Vec::new();
        read_file(&shared, false, &mut envs)?;
        if query.include_private {
            read_file(&private, true, &mut envs)?;
        }
        // `$shared` values go to every other environment, below their own.
        if let Some(i) = envs.iter().position(|e| e.name == SHARED) {
            let common = envs.remove(i);
            for env in &mut envs {
                for v in &common.variables {
                    if env.get(&v.name).is_none() {
                        env.variables.push(v.clone());
                    }
                }
            }
        }
        Ok(envs)
    }
}
