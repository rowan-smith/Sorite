//! Language providers: the registry of compiled-in providers, project and
//! task discovery across providers, and the bundled implementations.
//!
//! The contract (traits, descriptors, errors, snapshots, task plans) is
//! defined in `ide-language-api` and re-exported here.

mod bundled;
pub mod declared;
pub mod requirements;
pub mod toolchains;

use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::Arc;

use crate::language::LanguageId;

pub use bundled::{
    bundled_artifact_providers, bundled_listing_providers, bundled_providers,
    bundled_template_providers,
};
/// The provider contract itself lives in `ide-language-api` (ADR 0042);
/// it is re-exported here unchanged.
pub use ide_language_api::build_definition::{
    AgentBuild, AgentTests, BuildBlocked, BuildCode, BuildCodeKind, BuildDefinition, BuildInputs,
    BuildResults, BuildVariables, MAX_DEFINITION_FILES, definition_plan,
};
pub use ide_language_api::provider::*;
pub use ide_language_api::snapshot::{SnapshotEntry, SnapshotLimits, WorkspaceSnapshot};
pub use ide_language_api::task::{
    self, BuildArtifact, OutputParser, OutputStream, ParsedItem, Preparation, RawOutput,
    TaskAction, TaskDiagnostic, TaskOptions, TaskPlan, TaskSeverity, TestOutcome, TestResult,
};
pub use toolchains::toolchain_probes;

/// All provider implementations known to this build.
#[derive(Debug, Clone, Default)]
pub struct ProviderRegistry {
    providers: BTreeMap<ProviderId, Arc<dyn LanguageProvider>>,
    headers: BTreeMap<ProviderId, ide_contracts::ProviderHeader>,
}

/// The registration header of a compiled-in language provider.
pub fn provider_header(
    provider: &dyn LanguageProvider,
) -> Result<ide_contracts::ProviderHeader, ide_contracts::ContractError> {
    Ok(ide_contracts::ProviderHeader {
        id: ide_contracts::QualifiedId::parse(provider.id().as_str())?,
        contract: ide_contracts::ContractId::parse(PROVIDER_CONTRACT_ID)?,
        version: provider.contract(),
        origin: provider.origin(),
        target: ide_contracts::ExecutionTarget::Local,
    })
}

impl ProviderRegistry {
    /// The providers compiled into the IDE.
    pub fn bundled() -> Self {
        let mut registry = Self::default();
        for provider in bundled_providers() {
            registry.register(provider).expect("bundled ids are unique");
        }
        registry
    }

    /// Add a provider. Host code only (tests register fakes); manifests
    /// cannot call this. A provider written for another contract version
    /// is refused with [`ProviderError::Contract`].
    pub fn register(&mut self, provider: Arc<dyn LanguageProvider>) -> Result<(), ProviderError> {
        let id = provider.id().clone();
        if self.providers.contains_key(&id) {
            return Err(ProviderError::Invalid(format!(
                "provider `{id}` is already registered"
            )));
        }
        let contract = ide_contracts::ContractId::parse(PROVIDER_CONTRACT_ID)
            .map_err(ProviderError::Contract)?;
        let header = provider_header(provider.as_ref()).map_err(ProviderError::Contract)?;
        header
            .admit(&contract, PROVIDER_CONTRACT)
            .map_err(ProviderError::Contract)?;
        self.headers.insert(id.clone(), header);
        self.providers.insert(id, provider);
        Ok(())
    }

    /// Remove every provider an extension declared (PF-014), before the
    /// active extensions' declarations are registered again. Compiled-in
    /// providers stay.
    pub fn remove_declared(&mut self) {
        let declared: Vec<ProviderId> = self
            .headers
            .iter()
            .filter(|(_, h)| h.origin != ide_contracts::Origin::BuiltIn)
            .map(|(id, _)| id.clone())
            .collect();
        for id in declared {
            self.headers.remove(&id);
            self.providers.remove(&id);
        }
    }

    /// Whether `id` was declared by an extension rather than compiled in.
    pub fn is_declared(&self, id: &ProviderId) -> bool {
        self.headers
            .get(id)
            .is_some_and(|h| h.origin != ide_contracts::Origin::BuiltIn)
    }

    /// The header of every registered provider, in id order.
    pub fn headers(&self) -> Vec<ide_contracts::ProviderHeader> {
        self.headers.values().cloned().collect()
    }

    pub fn get(&self, id: &ProviderId) -> Option<&Arc<dyn LanguageProvider>> {
        self.providers.get(id)
    }

    pub fn iter(&self) -> impl Iterator<Item = &Arc<dyn LanguageProvider>> {
        self.providers.values()
    }

    /// Resolve manifest references (`role` → id text) into provider ids.
    /// Every reference must name a registered provider that offers that
    /// role.
    pub fn resolve(
        &self,
        references: &BTreeMap<ProviderRole, String>,
    ) -> Result<LanguageProviders, ProviderError> {
        let mut resolved = LanguageProviders::default();
        for (role, text) in references {
            let id = ProviderId::parse(text)?;
            let provider = self.get(&id).ok_or_else(|| {
                ProviderError::Invalid(format!("unknown {} provider `{id}`", role.label()))
            })?;
            if !provider.roles().contains(role) {
                return Err(ProviderError::Invalid(format!(
                    "provider `{id}` does not offer {}",
                    role.label()
                )));
            }
            resolved.by_role.insert(*role, id);
        }
        Ok(resolved)
    }
}

/// Run every provider's project discovery, isolating failures: an error or
/// panic in one provider is reported for that provider only.
pub fn discover_all(
    providers: &[Arc<dyn LanguageProvider>],
    snapshot: &WorkspaceSnapshot,
    cancel: &CancelToken,
) -> Result<DiscoveryReport, ProviderError> {
    let mut report = DiscoveryReport {
        truncated: snapshot.truncated,
        manifest_folders: manifest_folders(providers, snapshot),
        ..DiscoveryReport::default()
    };
    for provider in providers {
        cancel.check()?;
        if !provider.roles().contains(&ProviderRole::Project) {
            continue;
        }
        let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            provider.discover_projects(snapshot, cancel)
        }));
        match result {
            Ok(Ok(projects)) => report.projects.extend(projects),
            Ok(Err(ProviderError::Cancelled)) => return Err(ProviderError::Cancelled),
            Ok(Err(err)) => report
                .failures
                .push((provider.id().clone(), err.to_string())),
            Err(_) => report
                .failures
                .push((provider.id().clone(), "provider panicked".into())),
        }
    }
    report.projects.sort_by(|a, b| a.id.cmp(&b.id));
    Ok(report)
}

/// Ask each project's task provider (by the project's language) which
/// tasks it offers. Failures are isolated per provider; `Unsupported` means
/// the provider has none and is not a failure.
pub fn discover_tasks(
    report: &mut DiscoveryReport,
    task_providers: &[(LanguageId, Arc<dyn LanguageProvider>)],
    cancel: &CancelToken,
) -> Result<(), ProviderError> {
    let mut tasks = Vec::new();
    for project in &report.projects {
        cancel.check()?;
        let Some((_, provider)) = task_providers
            .iter()
            .find(|(language, _)| *language == project.language)
        else {
            continue;
        };
        if !provider.roles().contains(&ProviderRole::Tasks) {
            continue;
        }
        let result =
            std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| provider.tasks(project)));
        match result {
            Ok(Ok(found)) => tasks.extend(found.into_iter().filter(|t| t.project == project.id)),
            Ok(Err(ProviderError::Unsupported { .. })) => {}
            Ok(Err(ProviderError::Cancelled)) => return Err(ProviderError::Cancelled),
            Ok(Err(err)) => report
                .failures
                .push((provider.id().clone(), err.to_string())),
            Err(_) => report
                .failures
                .push((provider.id().clone(), "provider panicked".into())),
        }
    }
    tasks.sort_by(|a, b| (&a.project, &a.id).cmp(&(&b.project, &b.id)));
    tasks.dedup_by(|a, b| a.project == b.project && a.id == b.id);
    report.tasks = tasks;
    Ok(())
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct DiscoveryReport {
    pub projects: Vec<ProjectDescriptor>,
    /// Tasks the projects offer ([`discover_tasks`]).
    pub tasks: Vec<TaskDescriptor>,
    pub failures: Vec<(ProviderId, String)>,
    /// The snapshot hit a limit, so some projects may be missing.
    pub truncated: bool,
    /// Folders with a manifest of one of the providers, the packages of a
    /// workspace among them: an edit there can change what was found.
    /// Sorted, at most [`MAX_MANIFEST_FOLDERS`].
    pub manifest_folders: Vec<PathBuf>,
}

/// Folders in [`DiscoveryReport::manifest_folders`].
pub const MAX_MANIFEST_FOLDERS: usize = 1_024;

/// The folders of `snapshot` that hold a manifest of one of `providers`.
fn manifest_folders(
    providers: &[Arc<dyn LanguageProvider>],
    snapshot: &WorkspaceSnapshot,
) -> Vec<PathBuf> {
    let markers: Vec<RootMarker> = (providers.iter())
        .flat_map(|p| p.manifest_files().iter().copied())
        .collect();
    let folders: std::collections::BTreeSet<&str> = (snapshot.files())
        .filter(|f| markers.iter().any(|m| m.matches(f.file_name())))
        .map(SnapshotEntry::folder)
        .collect();
    (folders.into_iter().take(MAX_MANIFEST_FOLDERS))
        .map(|f| snapshot.absolute(f))
        .collect()
}

/// Most provider tests use the bundled ecosystems, so they run in the
/// default build (every ecosystem on).
#[cfg(all(test, feature = "rust", feature = "dotnet", feature = "python"))]
mod tests;

#[cfg(test)]
mod feature_tests;
