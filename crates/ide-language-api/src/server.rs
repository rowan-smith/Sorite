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
        }
    }
}
