//! Language server launch descriptions.

use std::path::PathBuf;

/// How to launch a language server.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ServerConfig {
    /// Stable id, e.g. `rust-analyzer`. One server instance runs per
    /// workspace root and id.
    pub id: String,
    pub command: PathBuf,
    pub args: Vec<String>,
    /// Answers to the server's `workspace/configuration` requests, by
    /// dotted section (`python` answers both `python` and
    /// `python.analysis`). `None`: every section is `null`.
    pub settings: Option<serde_json::Value>,
    /// Prefixes of environment variables the server needs from the IDE's
    /// environment (for example `CARGO_` for rust-analyzer), passed on
    /// besides the minimal set the process supervisor always passes.
    /// Variables that look like secrets are never passed.
    pub inherit_env: Vec<String>,
}

impl ServerConfig {
    /// A server started as `command args...`, with no settings. Named
    /// configurations (rust-analyzer, csharp-ls, Pyright) live in their
    /// ecosystem crates.
    pub fn new(id: &str, command: impl Into<PathBuf>, args: &[&str]) -> Self {
        Self {
            id: id.to_owned(),
            command: command.into(),
            args: args.iter().map(|a| (*a).to_owned()).collect(),
            settings: None,
            inherit_env: Vec::new(),
        }
    }

    /// The same server, passing on variables with these prefixes
    /// ([`Self::inherit_env`]).
    pub fn inheriting(mut self, prefixes: &[&str]) -> Self {
        self.inherit_env = prefixes.iter().map(|p| (*p).to_owned()).collect();
        self
    }
}
