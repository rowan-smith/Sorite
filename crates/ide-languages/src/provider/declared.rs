//! Providers declared by an extension's manifest (PF-014): a language
//! server or debug adapter the user installed, described as data.
//!
//! Nothing here is trusted beyond what the host checks: the program is a
//! tool name the host resolves and the user approves before any start
//! (see `ide-core`'s extension host); arguments are passed as they are;
//! options are data. This code only turns the declaration into the same
//! descriptors a compiled-in provider returns, with
//! [`Origin::Extension`](ide_contracts::Origin::Extension).

use std::path::PathBuf;

use ide_language_api::provider::{
    CancelToken, DebugConfig, DebugRequest, Invocation, LanguageProvider, LaunchPlan,
    ProjectDescriptor, ProviderError, ProviderId, ProviderRole, SemanticConfig,
};
use ide_language_api::snapshot::WorkspaceSnapshot;
use ide_language_api::{Capability, CapabilitySet, ServerConfig};

use crate::language::LanguageId;

/// What the declared program speaks.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DeclaredKind {
    LanguageServer,
    DebugAdapter,
}

/// A language a declared adapter serves, with the file patterns that
/// mark a folder as using it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DeclaredLanguage {
    pub id: LanguageId,
    pub extensions: Vec<String>,
    pub file_names: Vec<String>,
}

/// One `[[contributes.adapters]]` entry, already validated by the
/// manifest reader.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DeclaredAdapter {
    /// `<extension>/<adapter id>`.
    pub provider: ProviderId,
    pub extension: ide_contracts::ExtensionId,
    pub kind: DeclaredKind,
    pub languages: Vec<DeclaredLanguage>,
    /// The tool name; the host replaces it with the approved program.
    pub tool: String,
    pub args: Vec<String>,
    pub initialization_options: Option<serde_json::Value>,
    /// Debug adapters: `adapterID`.
    pub adapter_type: String,
    /// Debug adapters: `launch` arguments with `{program}` and `{cwd}`.
    pub launch: Option<serde_json::Value>,
}

impl DeclaredAdapter {
    fn matches(&self, file_name: &str) -> bool {
        self.languages.iter().any(|l| {
            l.file_names.iter().any(|n| n == file_name)
                || file_name
                    .rsplit_once('.')
                    .is_some_and(|(_, ext)| l.extensions.iter().any(|e| e == ext))
        })
    }
}

impl LanguageProvider for DeclaredAdapter {
    fn id(&self) -> &ProviderId {
        &self.provider
    }

    fn origin(&self) -> ide_contracts::Origin {
        ide_contracts::Origin::Extension {
            id: self.extension.clone(),
        }
    }

    fn roles(&self) -> &[ProviderRole] {
        match self.kind {
            DeclaredKind::LanguageServer => &[ProviderRole::Semantic],
            // The folder holding files of the language is the project a
            // file is debugged in.
            DeclaredKind::DebugAdapter => &[ProviderRole::Project, ProviderRole::Debug],
        }
    }

    fn debugs_single_files(&self) -> bool {
        self.kind == DeclaredKind::DebugAdapter
    }

    fn discover_projects(
        &self,
        snapshot: &WorkspaceSnapshot,
        cancel: &CancelToken,
    ) -> Result<Vec<ProjectDescriptor>, ProviderError> {
        if self.kind != DeclaredKind::DebugAdapter {
            return Ok(Vec::new());
        }
        cancel.check()?;
        let Some(language) = self.languages.first() else {
            return Ok(Vec::new());
        };
        if !snapshot.files().any(|f| self.matches(f.file_name())) {
            return Ok(Vec::new());
        }
        Ok(vec![ProjectDescriptor {
            id: format!("{}#.", self.provider),
            provider: self.provider.clone(),
            root: snapshot.root.clone(),
            language: language.id.clone(),
            targets: Vec::new(),
            model: Default::default(),
            toolchain: None,
        }])
    }

    fn semantic(&self) -> Result<SemanticConfig, ProviderError> {
        if self.kind != DeclaredKind::LanguageServer {
            return Err(ProviderError::unsupported(
                self.id(),
                ProviderRole::Semantic,
            ));
        }
        let mut server = ServerConfig::new(self.provider.as_str(), PathBuf::from(&self.tool), &[]);
        server.args = self.args.clone();
        server.initialization_options = self.initialization_options.clone();
        Ok(SemanticConfig {
            server,
            capabilities: CapabilitySet::empty()
                .with(Capability::Diagnostics)
                .with(Capability::Definition),
        })
    }

    fn debug_plan(&self, config: &DebugConfig) -> Result<LaunchPlan, ProviderError> {
        if self.kind != DeclaredKind::DebugAdapter {
            return Err(ProviderError::unsupported(self.id(), ProviderRole::Debug));
        }
        let DebugRequest::Launch { program, args } = &config.request else {
            return Err(ProviderError::Invalid(
                "declared debug adapters only launch programs".into(),
            ));
        };
        // The manifest's launch template has no place for arguments or
        // variables: refuse them rather than drop them (ADR 0063).
        let refused: Vec<&str> = [
            (!args.is_empty()).then_some("arguments"),
            (!config.env.is_empty()).then_some("environment variables"),
        ]
        .into_iter()
        .flatten()
        .collect();
        if !refused.is_empty() {
            return Err(ProviderError::Invalid(format!(
                "this extension's debug adapter cannot take {}",
                refused.join(" or ")
            )));
        }
        let cwd = match &config.cwd {
            Some(cwd) => cwd.clone(),
            None => program
                .parent()
                .map(PathBuf::from)
                .ok_or_else(|| ProviderError::Invalid("the program has no folder".into()))?,
        };
        let program_text = program.to_string_lossy().into_owned();
        let cwd_text = cwd.to_string_lossy().into_owned();
        let template = self
            .launch
            .clone()
            .unwrap_or_else(|| serde_json::json!({ "program": "{program}" }));
        let arguments = substitute(
            &template,
            &[("{program}", &program_text), ("{cwd}", &cwd_text)],
        );
        Ok(LaunchPlan {
            adapter: Invocation {
                program: PathBuf::from(&self.tool),
                args: self.args.clone(),
                cwd: cwd.clone(),
                env: Default::default(),
            },
            adapter_id: self.adapter_type.clone(),
            adapter_version: None,
            request: config.request.clone(),
            arguments,
            cwd,
            locals_without_side_effects: false,
            transport: ide_language_api::provider::AdapterTransport::Stdio,
        })
    }
}

fn substitute(value: &serde_json::Value, variables: &[(&str, &str)]) -> serde_json::Value {
    use serde_json::Value;
    match value {
        Value::String(text) => {
            let mut out = text.clone();
            for (name, value) in variables {
                out = out.replace(name, value);
            }
            Value::String(out)
        }
        Value::Array(items) => {
            Value::Array(items.iter().map(|v| substitute(v, variables)).collect())
        }
        Value::Object(map) => Value::Object(
            map.iter()
                .map(|(k, v)| (k.clone(), substitute(v, variables)))
                .collect(),
        ),
        other => other.clone(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn adapter(kind: DeclaredKind) -> DeclaredAdapter {
        DeclaredAdapter {
            provider: ProviderId::parse("example.fake/fake").unwrap(),
            extension: ide_contracts::ExtensionId::parse("example.fake").unwrap(),
            kind,
            languages: vec![DeclaredLanguage {
                id: LanguageId::new("fakelang"),
                extensions: vec!["fk".into()],
                file_names: Vec::new(),
            }],
            tool: "fake-tool".into(),
            args: vec!["--stdio".into(), "$(touch x); {root}".into()],
            initialization_options: Some(serde_json::json!({"a": 1})),
            adapter_type: "fake".into(),
            launch: Some(
                serde_json::json!({"program": "{program}", "cwd": "{cwd}", "x": "{program}{"}),
            ),
        }
    }

    #[test]
    fn a_language_server_is_a_bare_tool_with_literal_arguments() {
        let a = adapter(DeclaredKind::LanguageServer);
        assert_eq!(a.roles(), &[ProviderRole::Semantic]);
        let server = a.semantic().unwrap().server;
        assert_eq!(server.id, "example.fake/fake");
        assert_eq!(server.command, PathBuf::from("fake-tool"));
        assert_eq!(server.args, a.args, "arguments are passed as written");
        assert_eq!(server.initialization_options, a.initialization_options);
        assert!(matches!(
            a.origin(),
            ide_contracts::Origin::Extension { .. }
        ));
        assert!(
            a.debug_plan(&DebugConfig {
                env: Default::default(),
                cwd: None,
                name: String::new(),
                project: None,
                request: DebugRequest::Attach { process_id: 1 },
                toolchain: None,
                tools: Default::default(),
                adapter: None,
            })
            .is_err()
        );
    }

    #[test]
    fn a_debug_adapter_finds_folders_and_fills_its_launch() {
        let a = adapter(DeclaredKind::DebugAdapter);
        let snap = WorkspaceSnapshot::from_paths(std::path::Path::new("/w"), &["src/a.fk"]);
        let projects = a.discover_projects(&snap, &CancelToken::new()).unwrap();
        assert_eq!(projects.len(), 1);
        assert_eq!(projects[0].language.as_str(), "fakelang");
        let none = WorkspaceSnapshot::from_paths(std::path::Path::new("/w"), &["a.rs"]);
        assert!(
            a.discover_projects(&none, &CancelToken::new())
                .unwrap()
                .is_empty()
        );
        let plan = a
            .debug_plan(&DebugConfig {
                env: Default::default(),
                cwd: None,
                name: "a.fk".into(),
                project: Some(projects[0].id.clone()),
                request: DebugRequest::Launch {
                    program: PathBuf::from("/w/src/a.fk"),
                    args: Vec::new(),
                },
                toolchain: None,
                tools: Default::default(),
                adapter: None,
            })
            .unwrap();
        assert_eq!(plan.adapter_id, "fake");
        assert_eq!(plan.adapter.program, PathBuf::from("fake-tool"));
        assert_eq!(plan.cwd, PathBuf::from("/w/src"));
        assert_eq!(
            plan.arguments,
            serde_json::json!({"program": "/w/src/a.fk", "cwd": "/w/src", "x": "/w/src/a.fk{"})
        );
        assert!(a.semantic().is_err());
    }
}
