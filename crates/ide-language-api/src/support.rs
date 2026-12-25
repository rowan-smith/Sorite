//! Small helpers shared by the ecosystem crates: bounded file reads and a
//! provider that only names a language server.

use std::path::Path;

use crate::capability::{Capability, CapabilitySet};
use crate::provider::{
    ExperimentalServer, LanguageProvider, ProviderError, ProviderId, ProviderRole, SemanticConfig,
};
use crate::server::ServerConfig;

/// A built-in provider id; panics on an invalid literal (a programming
/// error caught by every test that builds the provider).
pub fn builtin_id(text: &str) -> ProviderId {
    ProviderId::parse(text).expect("bundled provider ids are valid")
}

/// The text of a regular file of at most `max_bytes`; `None` for a link,
/// a folder, a larger file or a read error.
pub fn read_small_file(path: &Path, max_bytes: u64) -> Option<String> {
    let meta = std::fs::symlink_metadata(path).ok()?;
    if !meta.is_file() || meta.len() > max_bytes {
        return None;
    }
    std::fs::read_to_string(path).ok()
}

/// Names the language server for a language, with what the LSP client
/// implements today (diagnostics and definition) as its capabilities.
#[derive(Debug)]
pub struct ServerProvider {
    id: ProviderId,
    server: ServerConfig,
    lens_commands: &'static [&'static str],
    refactorings: &'static [crate::refactoring::RefactorEntry],
    action_groups: Option<&'static crate::refactoring::ActionGroups>,
    relations: Vec<std::sync::Arc<dyn crate::relations::RelationProvider>>,
    inspections: &'static [crate::inspections::InspectionFamily],
    unused_code: Option<&'static crate::inspections::UnusedCode>,
    selection: Option<SelectionFn>,
    open: Option<OpenProjectFn>,
    experimental: Option<ExperimentalServer>,
}

/// How a server provider names the project to open
/// ([`LanguageProvider::open_project`]).
pub type OpenProjectFn = fn(&crate::provider::ProjectDescriptor, &mut ServerConfig);

/// How a server provider applies a project's selections
/// ([`LanguageProvider::apply_selection`]).
pub type SelectionFn =
    fn(&crate::provider::ProjectDescriptor, &[(String, String)], &mut ServerConfig) -> Vec<String>;

impl ServerProvider {
    pub fn new(id: &str, server: ServerConfig) -> Self {
        Self {
            id: builtin_id(id),
            server,
            lens_commands: &[],
            refactorings: &[],
            action_groups: None,
            relations: Vec::new(),
            inspections: &[],
            unused_code: None,
            selection: None,
            open: None,
            experimental: None,
        }
    }

    /// How the server honours a project's selections
    /// ([`LanguageProvider::apply_selection`]).
    pub fn with_selection(mut self, apply: SelectionFn) -> Self {
        self.selection = Some(apply);
        self
    }

    /// Which project the server is told to open
    /// ([`LanguageProvider::open_project`]).
    pub fn with_open_project(mut self, open: OpenProjectFn) -> Self {
        self.open = Some(open);
        self
    }

    /// An experimental alternative ([`LanguageProvider::experimental`]).
    pub fn experimental(mut self, experimental: ExperimentalServer) -> Self {
        self.experimental = Some(experimental);
        self
    }

    /// Server lens commands the editor may run itself
    /// ([`LanguageProvider::client_lens_commands`]).
    pub fn with_lens_commands(mut self, commands: &'static [&'static str]) -> Self {
        self.lens_commands = commands;
        self
    }
}

impl ServerProvider {
    /// The provider's refactoring table
    /// ([`LanguageProvider::refactorings`]).
    pub fn with_refactorings(
        mut self,
        table: &'static [crate::refactoring::RefactorEntry],
    ) -> Self {
        self.refactorings = table;
        self
    }

    /// Grouped code actions ([`LanguageProvider::action_groups`]).
    pub fn with_action_groups(mut self, groups: &'static crate::refactoring::ActionGroups) -> Self {
        self.action_groups = Some(groups);
        self
    }

    /// Inspection families ([`LanguageProvider::inspections`]).
    pub fn with_inspections(
        mut self,
        families: &'static [crate::inspections::InspectionFamily],
    ) -> Self {
        self.inspections = families;
        self
    }

    /// Unused-code rules ([`LanguageProvider::unused_code`]).
    pub fn with_unused_code(mut self, unused: &'static crate::inspections::UnusedCode) -> Self {
        self.unused_code = Some(unused);
        self
    }

    /// Cross-language relation providers ([`LanguageProvider::relations`]).
    pub fn with_relations(
        mut self,
        relations: Vec<std::sync::Arc<dyn crate::relations::RelationProvider>>,
    ) -> Self {
        self.relations = relations;
        self
    }
}

impl LanguageProvider for ServerProvider {
    fn refactorings(&self) -> &[crate::refactoring::RefactorEntry] {
        self.refactorings
    }
    fn action_groups(&self) -> Option<&'static crate::refactoring::ActionGroups> {
        self.action_groups
    }
    fn inspections(&self) -> &[crate::inspections::InspectionFamily] {
        self.inspections
    }
    fn unused_code(&self) -> Option<&'static crate::inspections::UnusedCode> {
        self.unused_code
    }
    fn relations(&self) -> Vec<std::sync::Arc<dyn crate::relations::RelationProvider>> {
        self.relations.clone()
    }
    fn id(&self) -> &ProviderId {
        &self.id
    }
    fn roles(&self) -> &[ProviderRole] {
        &[ProviderRole::Semantic]
    }
    fn client_lens_commands(&self) -> &[&'static str] {
        self.lens_commands
    }
    fn apply_selection(
        &self,
        project: &crate::provider::ProjectDescriptor,
        selected: &[(String, String)],
        server: &mut ServerConfig,
    ) -> Vec<String> {
        self.selection
            .map(|apply| apply(project, selected, server))
            .unwrap_or_default()
    }
    fn open_project(
        &self,
        project: &crate::provider::ProjectDescriptor,
        server: &mut ServerConfig,
    ) {
        if let Some(open) = self.open {
            open(project, server);
        }
    }
    fn experimental(&self) -> Option<ExperimentalServer> {
        self.experimental
    }
    fn semantic(&self) -> Result<SemanticConfig, ProviderError> {
        Ok(SemanticConfig {
            server: self.server.clone(),
            capabilities: CapabilitySet::empty()
                .with(Capability::Diagnostics)
                .with(Capability::Definition),
        })
    }
}
