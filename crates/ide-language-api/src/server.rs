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
    pub fn rust_analyzer() -> Self {
        Self {
            id: "rust-analyzer".into(),
            command: PathBuf::from("rust-analyzer"),
            args: Vec::new(),
            settings: None,
        }
    }

    /// Pyright's language server (MIT), installed by the user with npm or
    /// pip; it needs Node.js.
    pub fn pyright() -> Self {
        Self {
            id: "pyright".into(),
            command: PathBuf::from("pyright-langserver"),
            args: vec!["--stdio".into()],
            settings: None,
        }
    }

    /// csharp-ls (MIT), a Roslyn-based C# server the user installs with
    /// `dotnet tool install --global csharp-ls`.
    pub fn csharp_ls() -> Self {
        Self {
            id: "csharp-ls".into(),
            command: PathBuf::from("csharp-ls"),
            args: Vec::new(),
            settings: None,
        }
    }
}
